//! Update checking, verified installer download, and handoff to Mumo Setup.
//!
//! `UpdaterBackend` abstracts the update mechanism so the About page never
//! depends on a concrete packager. [`GitHubReleasesBackend`] checks GitHub
//! Releases for `Mumo_<version>_x64-setup.exe` and its `.sha256` checksum
//! (falling back to the GitHub asset digest), verifies SHA-256 before staging,
//! and hands off to the Windows installer after app exit.

use std::{
    fs,
    future::Future,
    io::Write as _,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Mutex,
    time::Duration,
};

use reqwest::{Client, StatusCode};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use tokio::sync::mpsc::UnboundedSender;

use crate::app_info;

const REQUEST_ERROR: &str = "アップデートを確認できませんでした。時間をおいて再試行してください。";
const DOWNLOAD_ERROR: &str =
    "アップデートのダウンロードに失敗しました。時間をおいて再試行してください。";
const HASH_MISMATCH_ERROR: &str =
    "インストーラーのハッシュ検証に失敗したため、アップデートを中止しました。";
const MISSING_HASH_ERROR: &str =
    "インストーラーのチェックサムが見つからないため、アプリ内更新を実行できません。";
const NO_IN_APP_UPDATE: &str =
    "この環境ではアプリ内更新を適用できません。リリースページからダウンロードしてください。";

/// Download progress in bytes; `total` is 0 when the size is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    pub received: u64,
    pub total: u64,
}

/// An update package staged and SHA-256 verified on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedUpdate {
    pub version: String,
    pub path: PathBuf,
}

/// Verified Windows installer asset discovered in a GitHub Release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallerAsset {
    pub name: String,
    pub download_url: String,
    pub size: Option<u64>,
    pub sha256_url: Option<String>,
    pub digest_sha256: Option<String>,
}

/// A newer release discovered from the update source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: String,
    pub notes: Option<String>,
    pub release_url: String,
    pub installer: Option<InstallerAsset>,
}

impl AvailableUpdate {
    /// True when this platform can download, verify, and run the installer in-app.
    pub fn can_install_in_app(&self) -> bool {
        cfg!(all(windows, target_arch = "x86_64")) && self.installer.is_some()
    }
}

/// Result of checking an update source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheck {
    /// The running version is the newest release.
    Current,
    /// The source has no release to compare against (e.g. no releases yet).
    Unavailable,
    /// A newer release exists.
    Available(AvailableUpdate),
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Abstraction over the update mechanism. All async methods run on the caller's tokio runtime.
pub trait UpdaterBackend: Send + Sync {
    /// Checks the source for a newer release.
    fn check(&self) -> BoxFuture<'_, Result<UpdateCheck, String>>;

    /// Downloads and verifies the update package, reporting byte progress through `progress`.
    fn download(
        &self,
        progress: UnboundedSender<DownloadProgress>,
    ) -> BoxFuture<'_, Result<StagedUpdate, String>>;

    /// Launches the staged installer after this process exits.
    fn apply_and_restart(&self, staged: StagedUpdate) -> BoxFuture<'_, Result<(), String>>;

    /// Stages the update to be applied when this process exits next time.
    fn apply_on_exit(&self, staged: StagedUpdate) -> Result<(), String>;
}

#[derive(Deserialize)]
struct LatestRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    digest: Option<String>,
}

/// Returns the expected Windows x64 installer filename produced by `Mumo.Setup`.
pub fn installer_filename(version: &str) -> String {
    format!("Mumo_{version}_x64-setup.exe")
}

/// Returns the expected SHA-256 sidecar filename produced alongside the installer.
pub fn checksum_filename(version: &str) -> String {
    format!("{}.sha256", installer_filename(version))
}

/// GitHub Releases updater backend with SHA-256 verification and Windows Setup handoff.
pub struct GitHubReleasesBackend {
    api_url: String,
    page_url: String,
    client: Client,
    download_client: Client,
    download_dir: PathBuf,
    last_update: Mutex<Option<AvailableUpdate>>,
}

impl GitHubReleasesBackend {
    /// Creates a backend targeting GitHub Releases of `app_info::REPOSITORY`.
    pub fn portable() -> Result<Self, String> {
        Ok(Self::with_config(
            format!(
                "https://api.github.com/repos/{}/releases/latest",
                app_info::REPOSITORY
            ),
            format!("https://github.com/{}/releases", app_info::REPOSITORY),
            github_client(true, Some(Duration::from_secs(10)))?,
            github_client(true, None)?,
            std::env::temp_dir().join("mumo-updates"),
        ))
    }

    fn with_config(
        api_url: String,
        page_url: String,
        client: Client,
        download_client: Client,
        download_dir: PathBuf,
    ) -> Self {
        Self {
            api_url,
            page_url,
            client,
            download_client,
            download_dir,
            last_update: Mutex::new(None),
        }
    }

    async fn check_latest(&self) -> Result<UpdateCheck, String> {
        let response = self
            .client
            .get(&self.api_url)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .map_err(|_| REQUEST_ERROR)?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(UpdateCheck::Unavailable);
        }
        let release = response
            .error_for_status()
            .map_err(|_| REQUEST_ERROR)?
            .json::<LatestRelease>()
            .await
            .map_err(|_| REQUEST_ERROR)?;
        let latest = app_info::parse_release_tag(&release.tag_name)?;
        let current =
            app_info::parse_release_tag(app_info::version()).expect("valid CARGO_PKG_VERSION");
        if !app_info::is_update_available(&current, &latest) {
            return Ok(UpdateCheck::Current);
        }
        let version = latest.to_string();
        let installer = find_installer_asset(&version, &release.assets);
        let update = AvailableUpdate {
            version,
            notes: release.body.filter(|b| !b.trim().is_empty()),
            release_url: format!("{}/tag/{}", self.page_url, release.tag_name),
            installer,
        };
        if let Ok(mut guard) = self.last_update.lock() {
            *guard = Some(update.clone());
        }
        Ok(UpdateCheck::Available(update))
    }

    /// Downloads and SHA-256 verifies the installer for a previously discovered update.
    pub async fn download_update(
        &self,
        update: &AvailableUpdate,
        progress: UnboundedSender<DownloadProgress>,
    ) -> Result<StagedUpdate, String> {
        let asset = update
            .installer
            .as_ref()
            .ok_or_else(|| NO_IN_APP_UPDATE.to_string())?;
        let expected_sha256 = self.resolve_expected_sha256(asset).await?;

        fs::create_dir_all(&self.download_dir).map_err(|_| DOWNLOAD_ERROR.to_string())?;
        let final_path = self.download_dir.join(&asset.name);
        let part_path = self.download_dir.join(format!("{}.part", asset.name));
        let _ = fs::remove_file(&part_path);

        let mut response = self
            .download_client
            .get(&asset.download_url)
            .header(reqwest::header::ACCEPT, "application/octet-stream")
            .send()
            .await
            .map_err(|_| DOWNLOAD_ERROR.to_string())?
            .error_for_status()
            .map_err(|_| DOWNLOAD_ERROR.to_string())?;

        let total = response
            .content_length()
            .or(asset.size)
            .unwrap_or(0);
        let _ = progress.send(DownloadProgress { received: 0, total });

        let mut file = fs::File::create(&part_path).map_err(|_| DOWNLOAD_ERROR.to_string())?;
        let mut hasher = Sha256::new();
        let mut received: u64 = 0;

        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    if file.write_all(&chunk).is_err() {
                        drop(file);
                        let _ = fs::remove_file(&part_path);
                        return Err(DOWNLOAD_ERROR.to_string());
                    }
                    hasher.update(&chunk);
                    received = received.saturating_add(chunk.len() as u64);
                    let _ = progress.send(DownloadProgress { received, total });
                }
                Ok(None) => break,
                Err(_) => {
                    drop(file);
                    let _ = fs::remove_file(&part_path);
                    return Err(DOWNLOAD_ERROR.to_string());
                }
            }
        }

        if file.sync_all().is_err() {
            drop(file);
            let _ = fs::remove_file(&part_path);
            return Err(DOWNLOAD_ERROR.to_string());
        }
        drop(file);

        let actual_sha256 = hex_lower(&hasher.finalize());
        if !actual_sha256.eq_ignore_ascii_case(&expected_sha256) {
            let _ = fs::remove_file(&part_path);
            return Err(HASH_MISMATCH_ERROR.to_string());
        }

        if final_path.exists() {
            let _ = fs::remove_file(&final_path);
        }
        fs::rename(&part_path, &final_path).map_err(|_| {
            let _ = fs::remove_file(&part_path);
            DOWNLOAD_ERROR.to_string()
        })?;

        Ok(StagedUpdate {
            version: update.version.clone(),
            path: final_path,
        })
    }

    async fn resolve_expected_sha256(&self, asset: &InstallerAsset) -> Result<String, String> {
        if let Some(sha_url) = &asset.sha256_url {
            let text = self
                .client
                .get(sha_url)
                .send()
                .await
                .map_err(|_| DOWNLOAD_ERROR.to_string())?
                .error_for_status()
                .map_err(|_| DOWNLOAD_ERROR.to_string())?
                .text()
                .await
                .map_err(|_| DOWNLOAD_ERROR.to_string())?;
            if let Some(hash) = parse_sha256_file(&text, &asset.name) {
                return Ok(hash);
            }
            return Err(HASH_MISMATCH_ERROR.to_string());
        }
        asset
            .digest_sha256
            .clone()
            .ok_or_else(|| MISSING_HASH_ERROR.to_string())
    }
}

impl UpdaterBackend for GitHubReleasesBackend {
    fn check(&self) -> BoxFuture<'_, Result<UpdateCheck, String>> {
        Box::pin(self.check_latest())
    }

    fn download(
        &self,
        progress: UnboundedSender<DownloadProgress>,
    ) -> BoxFuture<'_, Result<StagedUpdate, String>> {
        Box::pin(async move {
            let cached = self.last_update.lock().ok().and_then(|g| g.clone());
            let update = match cached {
                Some(update) => update,
                None => match self.check_latest().await? {
                    UpdateCheck::Available(update) => update,
                    _ => return Err(NO_IN_APP_UPDATE.to_string()),
                },
            };
            self.download_update(&update, progress).await
        })
    }

    fn apply_and_restart(&self, staged: StagedUpdate) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move { launch_staged_installer(&staged.path) })
    }

    fn apply_on_exit(&self, _staged: StagedUpdate) -> Result<(), String> {
        Err(NO_IN_APP_UPDATE.to_string())
    }
}

/// Launches the verified Windows installer after the current Mumo process exits.
#[cfg(windows)]
pub fn launch_staged_installer(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt as _;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if !path.is_file() {
        return Err("ダウンロード済みのインストーラーが見つかりませんでした。".to_string());
    }

    // Wait for the current process to exit before launching Burn so the setup
    // bootstrapper does not abort with exit code 1618 (running app locked).
    let script = concat!(
        "Wait-Process -Id ([int]$env:MUMO_UPDATE_PID) -Timeout 15 -ErrorAction SilentlyContinue; ",
        "$installed = (Get-ItemProperty -Path 'HKCU:\\Software\\Mumo\\Setup' -Name 'InstallFolder' -ErrorAction SilentlyContinue).InstallFolder; ",
        "if ($installed) { ",
        "  Start-Process -FilePath $env:MUMO_UPDATE_SETUP -ArgumentList '/updateonly','/R','/norestart' ",
        "} else { ",
        "  Start-Process -FilePath $env:MUMO_UPDATE_SETUP -ArgumentList '/R','/norestart' ",
        "}"
    );

    Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
        .env("MUMO_UPDATE_PID", std::process::id().to_string())
        .env("MUMO_UPDATE_SETUP", path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("インストーラーを起動できませんでした: {e}"))?;

    Ok(())
}

#[cfg(not(windows))]
pub fn launch_staged_installer(_path: &Path) -> Result<(), String> {
    Err(NO_IN_APP_UPDATE.to_string())
}

/// Opens a release page in the default browser without blocking the caller.
pub fn open_release_page(update: &AvailableUpdate) -> Result<(), String> {
    open::that_detached(&update.release_url)
        .map_err(|e| format!("リリースページを開けませんでした: {e}"))
}

fn find_installer_asset(version: &str, assets: &[ReleaseAsset]) -> Option<InstallerAsset> {
    let expected_exe = installer_filename(version);
    let expected_sha = checksum_filename(version);

    let exe = assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(&expected_exe))?;
    let sha_url = assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(&expected_sha))
        .map(|a| a.browser_download_url.clone());
    let digest_sha256 = exe
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|h| is_sha256_hex(h))
        .map(|h| h.to_ascii_lowercase());

    if sha_url.is_none() && digest_sha256.is_none() {
        return None;
    }

    Some(InstallerAsset {
        name: exe.name.clone(),
        download_url: exe.browser_download_url.clone(),
        size: exe.size,
        sha256_url: sha_url,
        digest_sha256,
    })
}

fn parse_sha256_file(contents: &str, expected_filename: &str) -> Option<String> {
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        if !is_sha256_hex(hash) {
            continue;
        }
        match parts.next() {
            None => return Some(hash.to_ascii_lowercase()),
            Some(file) => {
                let clean = file.trim_start_matches('*');
                if clean.eq_ignore_ascii_case(expected_filename) {
                    return Some(hash.to_ascii_lowercase());
                }
            }
        }
    }
    None
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn github_client(https_only: bool, timeout: Option<Duration>) -> Result<Client, String> {
    let mut builder = Client::builder()
        .https_only(https_only)
        // GitHub rejects requests without a User-Agent.
        .user_agent(concat!("Mumo/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15));
    if let Some(t) = timeout {
        builder = builder.timeout(t);
    }
    builder.build().map_err(|_| REQUEST_ERROR.to_string())
}

#[cfg(test)]
mod tests;
