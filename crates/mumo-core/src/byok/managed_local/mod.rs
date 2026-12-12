mod gguf;
mod hub;
#[cfg(windows)]
mod job;
mod runtime;

use std::{
    collections::HashMap,
    future::Future,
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

pub use hub::{Repository, Variant};
pub(crate) use runtime::Server;
pub use runtime::shutdown;

pub(crate) const PROVIDER_ID: &str = "mumo-local";
static CHANGES: Mutex<()> = Mutex::const_new(());
static INSTALLING: SyncMutex<Option<ActiveInstall>> = SyncMutex::new(None);
static LEGACY_PROFILES: LazyLock<SyncMutex<HashMap<String, Option<Profile>>>> =
    LazyLock::new(|| SyncMutex::new(HashMap::new()));
const CANCELLED: &str = "ダウンロードをキャンセルしました。";

struct ActiveInstall {
    id: uuid::Uuid,
    cancel: Option<watch::Sender<bool>>,
}

struct Cancellation(watch::Receiver<bool>);

impl Cancellation {
    fn check(&self) -> Result<(), String> {
        if *self.0.borrow() {
            Err(CANCELLED.into())
        } else {
            Ok(())
        }
    }

    async fn during<T>(&mut self, operation: impl Future<Output = T>) -> Result<T, String> {
        self.check()?;
        tokio::select! {
            biased;
            _ = self.0.wait_for(|cancelled| *cancelled) => Err(CANCELLED.into()),
            result = operation => Ok(result),
        }
    }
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
    let mut response = cancellation.during(client.get(url).send()).await?.and_then(|res| res.error_for_status())
        .map_err(|_| "ダウンロードに失敗しました。公開ファイルかどうかとネットワークを確認してください。")?;
    let mut file = tokio::fs::File::create(path).await.map_err(file_error)?;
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
            .map_err(|_| "ダウンロードが中断されました。")?
        {
            received += chunk.len() as u64;
            if received > size {
                return Err("配布元のファイルサイズが一致しません。".into());
            }
            file.write_all(&chunk).await.map_err(file_error)?;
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
    let flushed = file.flush().await.map_err(file_error);
    result?;
    flushed?;
    if received != size || crate::hex_lower(&hash.finalize()) != sha256 {
        return Err("ダウンロードしたファイルが配布元の内容と一致しません。".into());
    }
    file.sync_all().await.map_err(file_error)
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
    let staged_runtime = runtime::stage(&client, &runtime, &progress, cancellation).await?;
    if let Ok((model, _)) = find_model(&root, &runtime, &variant.sha256) {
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
mod tests {
    use super::*;
    use crate::test_http::{Response, serve};

    #[test]
    fn a_known_repo_name_alone_does_not_classify_an_installed_model() {
        let root = tempfile::tempdir().unwrap();
        let id = "b".repeat(64);
        let mut bytes = b"GGUF".to_vec();
        bytes.extend(3_u32.to_le_bytes());
        bytes.extend(0_u64.to_le_bytes());
        bytes.extend(0_u64.to_le_bytes());
        let model = InstalledModel {
            id: id.clone(),
            repo: "tencent/Hy-MT2-1.8B-GGUF".into(),
            file: "model.gguf".into(),
            size: bytes.len() as u64,
            profile: Profile::Chat,
        };
        let path = model_path(root.path(), &id);
        std::fs::write(
            path.with_extension("json"),
            serde_json::to_vec(&model).unwrap(),
        )
        .unwrap();
        std::fs::write(path, bytes).unwrap();

        assert!(matches!(
            read_model(root.path(), &id).unwrap().profile,
            Profile::Chat
        ));
    }

    #[tokio::test]
    async fn downloads_only_the_expected_model_bytes() {
        let bytes = b"GGUF fixture";
        let (base, server) = serve(
            (0..2)
                .map(|_| Response {
                    status: "200 OK",
                    content_type: "application/octet-stream",
                    extra_headers: String::new(),
                    body: bytes.to_vec(),
                })
                .collect(),
        )
        .await;
        let url = Url::parse(&base).unwrap();
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("model.gguf");
        let hash = crate::hex_lower(&Sha256::digest(bytes));
        let progress = tokio::sync::mpsc::unbounded_channel().0;
        let (_sender, receiver) = watch::channel(false);
        let mut cancellation = Cancellation(receiver);
        let client = Client::new();
        download(
            &client,
            url.clone(),
            &path,
            DownloadIntegrity {
                size: bytes.len() as u64,
                sha256: &hash,
            },
            "model",
            &progress,
            &mut cancellation,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(
            download(
                &client,
                url,
                &path,
                DownloadIntegrity {
                    size: bytes.len() as u64,
                    sha256: &"0".repeat(64)
                },
                "model",
                &progress,
                &mut cancellation,
            )
            .await
            .is_err()
        );
        assert_eq!(server.await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn cancellation_closes_the_partial_download_and_releases_the_install_slot() {
        use tokio::{net::TcpListener, time::timeout};

        let id = uuid::Uuid::new_v4();
        let (guard, mut cancellation) = InstallGuard::begin(id).unwrap();
        let root = tempfile::tempdir().unwrap();
        let partial = tempfile::NamedTempFile::new_in(root.path())
            .unwrap()
            .into_temp_path();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut [0_u8; 2048]).await.unwrap();
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nGGUF")
                .await
                .unwrap();
            std::future::pending::<()>().await;
        });
        let client = Client::new();
        let progress = tokio::sync::mpsc::unbounded_channel().0;
        let cancel_after_write = async {
            while std::fs::metadata(&partial).unwrap().len() == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(!local_model_cancel(uuid::Uuid::nil()));
            assert!(local_model_cancel(id));
        };
        let (result, ()) = timeout(Duration::from_secs(5), async {
            tokio::join!(
                download(
                    &client,
                    url,
                    &partial,
                    DownloadIntegrity {
                        size: 1000,
                        sha256: ""
                    },
                    "model",
                    &progress,
                    &mut cancellation
                ),
                cancel_after_write
            )
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap_err(), CANCELLED);
        assert!(guard.commit(&cancellation).is_err());
        drop(partial);
        assert_eq!(root.path().read_dir().unwrap().count(), 0);
        drop(guard);
        assert!(!local_model_cancel(id));
        let (guard, cancellation) = InstallGuard::begin(id).unwrap();
        guard.commit(&cancellation).unwrap();
        assert!(!local_model_cancel(id));
        server.abort();
    }
}
