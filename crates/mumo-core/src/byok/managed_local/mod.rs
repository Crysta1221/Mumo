mod gguf;
mod hub;
#[cfg(windows)]
mod job;
mod runtime;

use crate::net::download::{CANCELLED, Cancellation};
use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex as SyncMutex},
    time::Duration,
};

use crate::paths::AppPaths;
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc::UnboundedSender;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{Mutex, watch},
};

pub use hub::{
    PLAMO_0_8B_TERMS_URL, PRIMARY_LOCAL_MODEL_REPO, Repository, Variant, default_selected_variant,
    extract_quantization, is_recommended_variant, recommended_variant, repository_terms_url,
    source_repository_id, variant_quantization_label,
};
pub(crate) use runtime::Server;
pub use runtime::shutdown;

pub const PROVIDER_ID: &str = "mumo-local";
const DISK_SPACE_SAFETY_MARGIN_BYTES: u64 = 64 * 1024 * 1024;
const RUNTIME_EXTRACTED_OVERHEAD_FACTOR: u64 = 3;
static CHANGES: Mutex<()> = Mutex::const_new(());
static INSTALLING: SyncMutex<Option<ActiveInstall>> = SyncMutex::new(None);
static LEGACY_PROFILES: LazyLock<SyncMutex<HashMap<String, Option<Profile>>>> =
    LazyLock::new(|| SyncMutex::new(HashMap::new()));

/// Estimated download size for installing a local model variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DownloadSizeEstimate {
    pub model_bytes: u64,
    pub runtime_bytes: u64,
    pub total_bytes: u64,
    pub runtime_installed: bool,
}

/// Returns whether the current platform supports the built-in managed local runtime (Windows x64 / ARM64).
pub fn is_platform_supported() -> bool {
    runtime::is_platform_supported()
}

/// Returns whether the managed `llama.cpp` runtime binary is already installed.
pub fn is_runtime_installed(paths: &AppPaths) -> bool {
    runtime::is_installed(&paths.local_models_dir())
}

/// Returns the compressed download size of the managed runtime for the current platform, if supported.
pub fn runtime_download_size() -> Option<u64> {
    runtime::runtime_download_size()
}

/// Computes total download bytes, including the runtime archive only when not yet installed.
pub fn estimate_download_size(paths: &AppPaths, model_bytes: u64) -> DownloadSizeEstimate {
    estimate_download_size_with_state(
        model_bytes,
        is_runtime_installed(paths),
        runtime_download_size(),
    )
}

fn estimate_download_size_with_state(
    model_bytes: u64,
    runtime_installed: bool,
    runtime_archive_bytes: Option<u64>,
) -> DownloadSizeEstimate {
    let runtime_bytes = if runtime_installed {
        0
    } else {
        runtime_archive_bytes.unwrap_or(0)
    };
    DownloadSizeEstimate {
        model_bytes,
        runtime_bytes,
        total_bytes: model_bytes.saturating_add(runtime_bytes),
        runtime_installed,
    }
}

/// Formats a byte count using decimal MB / GB units across model, runtime, and total sizes.
pub fn format_size(bytes: u64) -> String {
    const GB: f64 = 1_000_000_000.0;
    const MB: f64 = 1_000_000.0;
    if bytes as f64 >= GB {
        format!("{:.2} GB", bytes as f64 / GB)
    } else if bytes >= 1_000_000 {
        format!("{:.0} MB", bytes as f64 / MB)
    } else if bytes == 0 {
        "0 MB".to_owned()
    } else {
        format!("{:.1} MB", (bytes as f64 / MB).max(0.1))
    }
}

/// Formats `received / total` in the exact same unit derived from `total` so progress displays stay consistent.
pub fn format_progress(received: u64, total: u64) -> String {
    const GB: f64 = 1_000_000_000.0;
    const MB: f64 = 1_000_000.0;
    if total == 0 {
        return format_size(received);
    }
    if total as f64 >= GB {
        format!("{:.2} / {:.2} GB", received as f64 / GB, total as f64 / GB)
    } else {
        format!(
            "{:.0} / {:.0} MB",
            received as f64 / MB,
            (total as f64 / MB).max(1.0)
        )
    }
}

fn required_disk_bytes(model_bytes: u64, runtime_bytes: u64) -> u64 {
    let runtime_need = runtime_bytes.saturating_mul(RUNTIME_EXTRACTED_OVERHEAD_FACTOR);
    model_bytes
        .saturating_add(runtime_need)
        .saturating_add(DISK_SPACE_SAFETY_MARGIN_BYTES)
}

fn check_disk_space_against(available: u64, required: u64) -> Result<(), String> {
    if available < required {
        return Err(format!(
            "ディスクの空き容量が不足しています（必要: 約{}、空き: {}）。不要なファイルを削除してからやり直してください。",
            format_size(required),
            format_size(available),
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn available_disk_bytes(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            lpDirectoryName: *const u16,
            lpFreeBytesAvailableToCaller: *mut u64,
            lpTotalNumberOfBytes: *mut u64,
            lpTotalNumberOfFreeBytes: *mut u64,
        ) -> i32;
    }
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free_available = 0_u64;
    let mut total_bytes = 0_u64;
    let mut total_free = 0_u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_available,
            &mut total_bytes,
            &mut total_free,
        )
    };
    (ok != 0).then_some(free_available)
}

#[cfg(not(windows))]
fn available_disk_bytes(_dir: &Path) -> Option<u64> {
    None
}

fn check_disk_space(dir: &Path, required: u64) -> Result<(), String> {
    if let Some(available) = available_disk_bytes(dir) {
        check_disk_space_against(available, required)?;
    }
    Ok(())
}

struct ActiveInstall {
    id: uuid::Uuid,
    cancel: Option<watch::Sender<bool>>,
}

struct InstallGuard;

impl InstallGuard {
    fn begin(id: uuid::Uuid) -> Result<(Self, Cancellation), String> {
        let mut active = INSTALLING.lock().expect("install lock");
        if active.is_some() {
            return Err("別のモデルをダウンロード中です。".into());
        }
        let (sender, receiver) = watch::channel(false);
        *active = Some(ActiveInstall {
            id,
            cancel: Some(sender),
        });
        Ok((Self, Cancellation(receiver)))
    }

    fn commit(&self, cancellation: &Cancellation) -> Result<(), String> {
        let mut active = INSTALLING.lock().expect("install lock");
        cancellation.check()?;
        // Cancellation and publication share this lock so only one can win.
        active.as_mut().expect("active install").cancel = None;
        Ok(())
    }
}

impl Drop for InstallGuard {
    fn drop(&mut self) {
        *INSTALLING.lock().expect("install lock") = None;
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    Chat,
    Plamo,
    Hunyuan,
    TranslateGemma,
    Index,
}

impl Profile {
    pub fn translation_only(self) -> bool {
        !matches!(self, Self::Chat)
    }

    pub(crate) fn parallel_slots(self) -> usize {
        if self.translation_only() { 4 } else { 1 }
    }

    fn from_quantized_base(repo: &str) -> Option<Self> {
        match repo.to_ascii_lowercase().as_str() {
            "pfnet/plamo-3-translate-0.8b"
            | "pfnet/plamo-3-translate-2b"
            | "pfnet/plamo-3-translate-8b"
            | "pfnet/plamo-3-translate-31b" => Some(Self::Plamo),
            "tencent/hy-mt2-1.8b" | "tencent/hy-mt2-7b" | "tencent/hy-mt2-30b-a3b" => {
                Some(Self::Hunyuan)
            }
            "google/translategemma-4b-it"
            | "google/translategemma-12b-it"
            | "google/translategemma-27b-it" => Some(Self::TranslateGemma),
            "indexteam/index-translate-2b" | "indexteam/index-translate-9b" => Some(Self::Index),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct InstalledModel {
    pub id: String,
    pub repo: String,
    pub file: String,
    pub size: u64,
    pub profile: Profile,
}

#[derive(Clone, Serialize)]
pub struct Progress {
    pub phase: &'static str,
    pub received: u64,
    pub total: u64,
}

fn file_error(error: impl std::fmt::Display) -> String {
    format!("ローカルモデルを保存できませんでした: {error}")
}

fn write_error(error: std::io::Error) -> String {
    // Windows ERROR_DISK_FULL (112) / ERROR_HANDLE_DISK_FULL (39) or Unix ENOSPC (28)
    if matches!(error.raw_os_error(), Some(112 | 39 | 28))
        || error.kind() == std::io::ErrorKind::StorageFull
    {
        return "ディスクの空き容量が不足したためダウンロードを中断しました。空き容量を確保してからやり直してください。".into();
    }
    file_error(error)
}

fn client() -> Result<Client, String> {
    Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(2 * 60 * 60))
        .build()
        .map_err(|e| e.to_string())
}

struct DownloadIntegrity<'a> {
    size: u64,
    sha256: &'a str,
}

async fn download(
    client: &Client,
    url: Url,
    path: &Path,
    integrity: DownloadIntegrity<'_>,
    phase: &'static str,
    progress: &UnboundedSender<Progress>,
    cancellation: &mut Cancellation,
) -> Result<(), String> {
    let DownloadIntegrity { size, sha256 } = integrity;
    let mut response = cancellation
        .during(client.get(url).send())
        .await?
        .and_then(|res| res.error_for_status())
        .map_err(|_| "ダウンロードに失敗しました。ネットワーク接続と配布元を確認してください。")?;
    let mut file = tokio::fs::File::create(path).await.map_err(write_error)?;
    let mut hash = Sha256::new();
    let mut received = 0_u64;
    let mut last_report = std::time::Instant::now();
    let _ = progress.send(Progress {
        phase,
        received,
        total: size,
    });
    let result: Result<(), String> = async {
        while let Some(chunk) = cancellation
            .during(response.chunk())
            .await?
            .map_err(|_| {
                "ネットワーク接続が切断されたためダウンロードが中断されました。接続を確認してやり直してください。"
            })?
        {
            received += chunk.len() as u64;
            if received > size {
                return Err("配布元のファイルサイズが一致しません。".into());
            }
            file.write_all(&chunk).await.map_err(write_error)?;
            hash.update(&chunk);
            if received == size || last_report.elapsed() >= Duration::from_millis(125) {
                let _ = progress.send(Progress {
                    phase,
                    received,
                    total: size,
                });
                last_report = std::time::Instant::now();
            }
        }
        Ok(())
    }
    .await;
    // Tokio may still be writing on Windows; close the handle before the temporary path is dropped.
    let flushed = file.flush().await.map_err(write_error);
    result?;
    flushed?;
    if received != size {
        return Err(
            "ダウンロードが途中で中断されました。ネットワーク接続を確認してやり直してください。"
                .into(),
        );
    }
    if crate::hex_lower(&hash.finalize()) != sha256 {
        return Err("ダウンロードしたファイルが配布元の内容と一致しません。".into());
    }
    file.sync_all().await.map_err(write_error)
}

fn model_path(root: &Path, id: &str) -> PathBuf {
    root.join(format!("{id}.gguf"))
}

fn read_model(root: &Path, id: &str) -> Result<InstalledModel, String> {
    let missing = || "このローカルモデルはダウンロードされていません。".to_string();
    if !hub::valid_hash(id, 64) {
        return Err(missing());
    }
    let data = std::fs::read(root.join(format!("{id}.json"))).map_err(|_| missing())?;
    let mut model: InstalledModel = serde_json::from_slice(&data).map_err(|_| missing())?;
    let path = model_path(root, id);
    if model.id != id || std::fs::metadata(&path).map_or(true, |meta| meta.len() != model.size) {
        return Err(missing());
    }
    if !model.profile.translation_only() {
        // Older imports saved as Chat can be recognized without another download or a read per passage.
        let mut profiles = LEGACY_PROFILES.lock().expect("profiles lock");
        let detected = profiles
            .entry(model.id.clone())
            .or_insert_with(|| gguf::translation_profile(&path));
        model.profile = detected.unwrap_or(Profile::Chat);
    }
    Ok(model)
}

fn find_model(models: &Path, legacy: &Path, id: &str) -> Result<(InstalledModel, PathBuf), String> {
    read_model(models, id)
        .map(|model| (model, model_path(models, id)))
        .or_else(|_| read_model(legacy, id).map(|model| (model, model_path(legacy, id))))
}

pub async fn local_model_variants(source: String) -> Result<hub::Repository, String> {
    hub::inspect(&client()?, &source).await
}

pub fn local_models_list(paths: &AppPaths) -> Result<Vec<InstalledModel>, String> {
    let mut models = HashMap::new();
    for root in [paths.models_dir(), paths.local_models_dir()] {
        let entries = match std::fs::read_dir(&root) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err.to_string()),
        };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name();
            if let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".json"))
                && let Ok(model) = read_model(&root, id)
            {
                models.entry(model.id.clone()).or_insert(model);
            }
        }
    }
    let mut models: Vec<_> = models.into_values().collect();
    models.sort_by(|a, b| a.repo.cmp(&b.repo).then(a.file.cmp(&b.file)));
    Ok(models)
}

pub fn local_model_cancel(download_id: uuid::Uuid) -> bool {
    let active = INSTALLING.lock().expect("install lock");
    active
        .as_ref()
        .filter(|install| install.id == download_id)
        .and_then(|install| install.cancel.as_ref())
        .is_some_and(|sender| sender.send(true).is_ok())
}

pub async fn local_model_install(
    paths: &AppPaths,
    download_id: uuid::Uuid,
    source: String,
    revision: String,
    file: String,
    progress: UnboundedSender<Progress>,
) -> Result<Option<InstalledModel>, String> {
    runtime::check_platform()?;
    let (installing, mut cancellation) = InstallGuard::begin(download_id)?;
    let _ = progress.send(Progress {
        phase: "prepare",
        received: 0,
        total: 0,
    });
    match install_model(
        paths,
        source,
        revision,
        file,
        progress,
        &installing,
        &mut cancellation,
    )
    .await
    {
        Err(error) if error == CANCELLED => Ok(None),
        result => result.map(Some),
    }
}

async fn install_model(
    paths: &AppPaths,
    source: String,
    revision: String,
    file: String,
    progress: UnboundedSender<Progress>,
    installing: &InstallGuard,
    cancellation: &mut Cancellation,
) -> Result<InstalledModel, String> {
    let client = client()?;
    let repository = cancellation
        .during(hub::inspect(&client, &source))
        .await??;
    if repository.revision != revision {
        return Err("配布ファイルが更新されました。量子化版を選び直してください。".into());
    }
    let variant = repository
        .variants
        .into_iter()
        .find(|entry| entry.file == file)
        .ok_or("選択した量子化版が見つかりませんでした。")?;
    let root = paths.models_dir();
    let runtime = paths.local_models_dir();
    std::fs::create_dir_all(&root).map_err(file_error)?;
    std::fs::create_dir_all(&runtime).map_err(file_error)?;
    let already_installed = find_model(&root, &runtime, &variant.sha256).ok();
    let estimate = estimate_download_size(paths, variant.size);
    let model_need = if already_installed.is_some() {
        0
    } else {
        estimate.model_bytes
    };
    if estimate.runtime_bytes > 0 {
        check_disk_space(&runtime, required_disk_bytes(0, estimate.runtime_bytes))?;
    }
    if model_need > 0 {
        check_disk_space(
            &root,
            required_disk_bytes(model_need, estimate.runtime_bytes),
        )?;
    }
    let staged_runtime = runtime::stage(&client, &runtime, &progress, cancellation).await?;
    if let Some((model, _)) = already_installed {
        installing.commit(cancellation)?;
        runtime::publish(&runtime, staged_runtime)?;
        return Ok(model);
    }
    let temporary = tempfile::NamedTempFile::new_in(&root).map_err(file_error)?;
    // Close the temporary file before reopening it for async writes on Windows.
    let temporary = temporary.into_temp_path();
    download(
        &client,
        hub::download_url(&repository.repo, &revision, &variant.file),
        &temporary,
        DownloadIntegrity {
            size: variant.size,
            sha256: &variant.sha256,
        },
        "model",
        &progress,
        cancellation,
    )
    .await?;
    let mut magic = [0_u8; 4];
    let mut downloaded = tokio::fs::File::open(&temporary)
        .await
        .map_err(file_error)?;
    if downloaded.read_exact(&mut magic).await.is_err() || &magic != b"GGUF" {
        return Err("配布ファイルがGGUF形式ではありません。".into());
    }
    drop(downloaded);
    let base_profile = repository
        .quantized_base
        .as_deref()
        .and_then(Profile::from_quantized_base);
    let installed = InstalledModel {
        profile: gguf::translation_profile(&temporary)
            .or(base_profile)
            .unwrap_or(Profile::Chat),
        repo: repository.repo,
        id: variant.sha256,
        file: variant.file,
        size: variant.size,
    };
    let _changes = CHANGES.lock().await;
    let mut metadata = tempfile::NamedTempFile::new_in(&root).map_err(file_error)?;
    metadata
        .write_all(&serde_json::to_vec(&installed).map_err(file_error)?)
        .map_err(file_error)?;
    installing.commit(cancellation)?;
    runtime::publish(&runtime, staged_runtime)?;
    temporary
        .persist(model_path(&root, &installed.id))
        .map_err(file_error)?;
    if let Err(error) = metadata.persist(root.join(format!("{}.json", installed.id))) {
        let _ = std::fs::remove_file(model_path(&root, &installed.id));
        return Err(file_error(error));
    }
    Ok(installed)
}

pub async fn local_model_remove(paths: &AppPaths, id: String) -> Result<(), String> {
    let _changes = CHANGES.try_lock().map_err(|_| "別のモデルを処理中です。")?;
    let (_, path) = find_model(&paths.models_dir(), &paths.local_models_dir(), &id)?;
    runtime::release(&id).await?;
    std::fs::remove_file(&path).map_err(file_error)?;
    std::fs::remove_file(path.with_extension("json")).map_err(file_error)
}

pub(crate) async fn prepare(
    paths: &AppPaths,
    id: &str,
) -> Result<(std::sync::Arc<Server>, Profile), String> {
    let _changes = CHANGES.lock().await;
    let runtime = paths.local_models_dir();
    let (model, path) = find_model(&paths.models_dir(), &runtime, id)?;
    let server = runtime::start(&runtime, id, &path, model.profile).await?;
    Ok((server, model.profile))
}

#[cfg(test)]
mod tests;
