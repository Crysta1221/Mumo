use super::{Cancellation, Profile, Progress};
#[cfg(not(windows))]
use reqwest::Client;
#[cfg(not(windows))]
use std::{path::Path, sync::Arc};
#[cfg(not(windows))]
use tokio::sync::mpsc::UnboundedSender;

#[cfg(windows)]
mod windows {
    use std::{
        net::TcpListener,
        os::windows::process::CommandExt,
        path::{Path, PathBuf},
        process::{Command, Stdio},
        sync::{Arc, Mutex, Weak},
        time::Duration,
    };

    use reqwest::{Client, Url, redirect::Policy};
    use tokio::sync::mpsc::UnboundedSender;

    use super::{Cancellation, Profile, Progress};
    use crate::byok::managed_local::job::ServerProcess;
    use crate::byok::managed_local::{DownloadIntegrity, download, file_error};

    const VERSION: &str = "b12758";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    pub(super) const RUNTIME_ARCHIVE_SIZE_X64: u64 = 25_273_544;
    pub(super) const RUNTIME_ARCHIVE_SIZE_ARM64: u64 = 13_342_685;
    static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    static SERVERS: Mutex<Servers> = Mutex::new(Servers {
        active: None,
        started: Vec::new(),
        exiting: false,
    });

    struct Servers {
        active: Option<Arc<Server>>,
        started: Vec<Weak<Server>>,
        exiting: bool,
    }

    pub(crate) struct Server {
        id: String,
        process: ServerProcess,
        pub(crate) url: String,
        pub(crate) key: String,
        pub(crate) client: Client,
    }

    impl Server {
        pub(in crate::byok) fn alive(&self) -> bool {
            self.process.alive()
        }

        fn stop(&self) {
            self.process.stop();
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop();
        }
    }

    pub fn shutdown() {
        let mut servers = SERVERS.lock().expect("servers lock");
        servers.exiting = true;
        for server in servers.started.iter().filter_map(Weak::upgrade) {
            server.stop();
        }
        servers.active = None;
    }

    pub(in crate::byok::managed_local) fn check_platform() -> Result<(), String> {
        if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
            Ok(())
        } else {
            Err("内蔵のローカルLLMは64ビット版Windows（x64 / ARM64）で利用できます。".into())
        }
    }

    pub(in crate::byok::managed_local) fn is_platform_supported() -> bool {
        check_platform().is_ok()
    }

    pub(in crate::byok::managed_local) fn runtime_archive_spec()
    -> Option<(&'static str, u64, &'static str)> {
        if cfg!(target_arch = "aarch64") {
            Some((
                "arm64",
                RUNTIME_ARCHIVE_SIZE_ARM64,
                "48bbc84b35afce057df9efffb5ddb266ff7e537f20f8719a135df43aa7efd5eb",
            ))
        } else if cfg!(target_arch = "x86_64") {
            Some((
                "x64",
                RUNTIME_ARCHIVE_SIZE_X64,
                "cc705feb715dd11e2710007710d878e19e16a5a6f6a8d003bf9dda6ded4fe6c8",
            ))
        } else {
            None
        }
    }

    pub(in crate::byok::managed_local) fn runtime_download_size() -> Option<u64> {
        runtime_archive_spec().map(|(_, size, _)| size)
    }

    fn directory(root: &Path) -> PathBuf {
        root.join(format!("llama-{VERSION}"))
    }

    pub(in crate::byok::managed_local) fn is_installed(root: &Path) -> bool {
        directory(root).join("llama-server.exe").is_file()
    }

    pub(in crate::byok::managed_local) async fn stage(
        client: &Client,
        root: &Path,
        progress: &UnboundedSender<Progress>,
        cancellation: &mut Cancellation,
    ) -> Result<Option<tempfile::TempDir>, String> {
        if is_installed(root) {
            return Ok(None);
        }
        let Some((arch, size, hash)) = runtime_archive_spec() else {
            check_platform()?;
            unreachable!();
        };
        let archive = tempfile::NamedTempFile::new_in(root)
            .map_err(file_error)?
            .into_temp_path();
        let url = Url::parse(&format!("https://github.com/ggml-org/llama.cpp/releases/download/{VERSION}/llama-{VERSION}-bin-win-cpu-{arch}.zip")).expect("valid llama.cpp release URL");
        download(
            client,
            url,
            &archive,
            DownloadIntegrity { size, sha256: hash },
            "runtime",
            progress,
            cancellation,
        )
        .await?;
        cancellation.check()?;
        let _ = progress.send(Progress {
            phase: "extracting",
            received: 0,
            total: 0,
        });
        let staging = tempfile::tempdir_in(root).map_err(file_error)?;
        let staged = tokio::task::spawn_blocking(move || -> Result<_, String> {
            let tar = std::env::var_os("SystemRoot")
                .map(PathBuf::from)
                .ok_or("Windowsのシステムフォルダーが見つかりません。")?
                .join("System32/tar.exe");
            let status = Command::new(tar)
                .arg("-xf")
                .arg(&*archive)
                .arg("-C")
                .arg(staging.path())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(file_error)?;
            if !status.success() || !staging.path().join("llama-server.exe").is_file() {
                return Err("llama.cppの実行ファイルを展開できませんでした。".into());
            }
            archive.close().map_err(file_error)?;
            Ok(staging)
        })
        .await
        .map_err(file_error)??;
        cancellation.check()?;
        Ok(Some(staged))
    }

    pub(in crate::byok::managed_local) fn publish(
        root: &Path,
        staged: Option<tempfile::TempDir>,
    ) -> Result<(), String> {
        if let Some(staged) = staged {
            let target = directory(root);
            if target.exists() && !is_installed(root) {
                let _ = std::fs::remove_dir_all(&target);
            }
            if !is_installed(root) {
                std::fs::rename(staged.path(), &target).map_err(file_error)?;
                // Ownership of the directory moved to `target`; avoid spurious drop cleanup.
                let _ = staged.keep();
            }
        }
        Ok(())
    }

    pub(in crate::byok::managed_local) async fn release(id: &str) -> Result<(), String> {
        let _starting = STARTING.lock().await;
        let mut servers = SERVERS.lock().expect("servers lock");
        if servers
            .active
            .as_ref()
            .is_some_and(|server| server.id == id)
        {
            servers.active = None;
        }
        if servers
            .started
            .iter()
            .filter_map(Weak::upgrade)
            .any(|server| server.id == id)
        {
            return Err("このモデルは翻訳に使用中です。完了後にもう一度お試しください。".into());
        }
        Ok(())
    }

    pub(in crate::byok::managed_local) async fn start(
        root: &Path,
        id: &str,
        model: &Path,
        profile: Profile,
    ) -> Result<Arc<Server>, String> {
        check_platform()?;
        let _starting = STARTING.lock().await;
        {
            let mut servers = SERVERS.lock().expect("servers lock");
            if let Some(server) = servers
                .active
                .as_ref()
                .filter(|server| server.id == id && server.alive())
            {
                return Ok(server.clone());
            }
            // Existing requests hold an Arc so changing the model cannot interrupt their response.
            servers.active = None;
        }
        let launcher = directory(root).join("llama-server.exe");
        if !launcher.is_file() {
            return Err("実行環境が見つかりません。設定からモデルを追加し直してください。".into());
        }
        let key = uuid::Uuid::new_v4().to_string();
        let port = TcpListener::bind(("127.0.0.1", 0))
            .and_then(|socket| socket.local_addr())
            .map_err(file_error)?
            .port();
        let url = format!("http://127.0.0.1:{port}/v1");
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(10 * 60))
            .build()
            .map_err(file_error)?;
        let server = {
            let mut servers = SERVERS.lock().expect("servers lock");
            if servers.exiting {
                return Err("Mumoを終了しています。".into());
            }
            let mut command = Command::new(&launcher);
            if matches!(profile, Profile::TranslateGemma) {
                command.args(["--no-jinja", "--chat-template", "gemma"]);
            } else {
                command.arg("--jinja");
            }
            let slots = profile.parallel_slots();
            // llama-server divides the total context among its parallel sequences.
            let context_size = 4096 * slots;
            command.arg("--model").arg(model).args([
                "--alias",
                id,
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--no-prefill-assistant",
                "--ctx-size",
                &context_size.to_string(),
                "--parallel",
                &slots.to_string(),
                "--n-gpu-layers",
                "0",
                "--no-webui",
            ]);
            let process = ServerProcess::launch(&command, &key).map_err(file_error)?;
            let server = Arc::new(Server {
                id: id.into(),
                process,
                key,
                url,
                client,
            });
            servers.started.retain(|child| child.strong_count() > 0);
            servers.started.push(Arc::downgrade(&server));
            server
        };
        let ready = tokio::time::timeout(Duration::from_secs(120), async {
            while server.alive() {
                if let Ok(response) = server
                    .client
                    .get(format!("{}/models", server.url))
                    .bearer_auth(&server.key)
                    .timeout(Duration::from_secs(2))
                    .send()
                    .await
                    && response.status().is_success()
                    && response
                        .json::<serde_json::Value>()
                        .await
                        .ok()
                        .and_then(|body| {
                            body.pointer("/data/0/id")
                                .and_then(|id| id.as_str().map(str::to_string))
                        })
                        .as_deref()
                        == Some(id)
                    && server
                        .client
                        .get(format!("{}/health", server.url))
                        .timeout(Duration::from_secs(2))
                        .send()
                        .await
                        .is_ok_and(|response| response.status().is_success())
                {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            false
        })
        .await
        .unwrap_or(false);
        if !ready {
            return Err("モデルを読み込めませんでした。このGGUFがllama.cppに対応しているか確認してください。".into());
        }
        SERVERS.lock().expect("servers lock").active = Some(server.clone());
        Ok(server)
    }
}

#[cfg(windows)]
pub(crate) use windows::Server;
#[cfg(windows)]
pub use windows::shutdown;
#[cfg(windows)]
pub(super) use windows::{
    check_platform, is_installed, is_platform_supported, publish, release, runtime_download_size,
    stage, start,
};

#[cfg(not(windows))]
pub(crate) struct Server {
    pub(crate) url: String,
    pub(crate) key: String,
    pub(crate) client: Client,
}
#[cfg(not(windows))]
impl Server {
    pub(in crate::byok) fn alive(&self) -> bool {
        false
    }
}
#[cfg(not(windows))]
pub fn shutdown() {}
#[cfg(not(windows))]
pub(super) fn check_platform() -> Result<(), String> {
    Err("内蔵のローカルLLMは64ビット版Windows（x64 / ARM64）で利用できます。".into())
}
#[cfg(not(windows))]
pub(super) fn is_platform_supported() -> bool {
    false
}
#[cfg(not(windows))]
pub(super) fn is_installed(_: &Path) -> bool {
    false
}
#[cfg(not(windows))]
pub(super) fn runtime_download_size() -> Option<u64> {
    None
}
#[cfg(not(windows))]
pub(super) async fn stage(
    _: &Client,
    _: &Path,
    _: &UnboundedSender<Progress>,
    _: &mut Cancellation,
) -> Result<Option<tempfile::TempDir>, String> {
    check_platform()?;
    unreachable!()
}
#[cfg(not(windows))]
pub(super) fn publish(_: &Path, _: Option<tempfile::TempDir>) -> Result<(), String> {
    check_platform()
}
#[cfg(not(windows))]
pub(super) async fn release(_: &str) -> Result<(), String> {
    check_platform()
}
#[cfg(not(windows))]
pub(super) async fn start(_: &Path, _: &str, _: &Path, _: Profile) -> Result<Arc<Server>, String> {
    check_platform()?;
    unreachable!()
}
