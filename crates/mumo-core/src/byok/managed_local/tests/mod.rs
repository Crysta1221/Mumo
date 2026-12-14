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

#[test]
fn download_size_includes_runtime_only_when_not_installed() {
    let model_bytes = 573 * 1024 * 1024;
    let runtime_bytes = 25_273_544;

    let first = estimate_download_size_with_state(model_bytes, false, Some(runtime_bytes));
    assert!(!first.runtime_installed);
    assert_eq!(first.model_bytes, model_bytes);
    assert_eq!(first.runtime_bytes, runtime_bytes);
    assert_eq!(first.total_bytes, model_bytes + runtime_bytes);

    let subsequent = estimate_download_size_with_state(model_bytes, true, Some(runtime_bytes));
    assert!(subsequent.runtime_installed);
    assert_eq!(subsequent.model_bytes, model_bytes);
    assert_eq!(subsequent.runtime_bytes, 0);
    assert_eq!(subsequent.total_bytes, model_bytes);

    // Switching quantization updates total immediately.
    let larger_model = 900 * 1024 * 1024;
    let switched = estimate_download_size_with_state(larger_model, false, Some(runtime_bytes));
    assert_eq!(switched.total_bytes, larger_model + runtime_bytes);
}

#[test]
fn estimate_download_size_detects_installed_runtime_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path().join("config"), dir.path().join("local"));
    let model_bytes = 573 * 1024 * 1024;

    let before = estimate_download_size(&paths, model_bytes);
    assert!(!before.runtime_installed);
    if let Some(rt_size) = runtime_download_size() {
        assert_eq!(before.runtime_bytes, rt_size);
        assert_eq!(before.total_bytes, model_bytes + rt_size);
    }

    #[cfg(windows)]
    {
        let rt_dir = paths.local_models_dir().join("llama-b12758");
        std::fs::create_dir_all(&rt_dir).unwrap();
        std::fs::write(rt_dir.join("llama-server.exe"), b"stub").unwrap();
        assert!(is_runtime_installed(&paths));
        let after = estimate_download_size(&paths, model_bytes);
        assert!(after.runtime_installed);
        assert_eq!(after.runtime_bytes, 0);
        assert_eq!(after.total_bytes, model_bytes);
    }
}

#[test]
fn size_formatting_uses_consistent_units() {
    assert_eq!(format_size(0), "0 MB");
    assert_eq!(format_size(500 * 1000), "0.5 MB");
    assert_eq!(format_size(25 * 1000 * 1000), "25 MB");
    assert_eq!(format_size(573 * 1000 * 1000), "573 MB");
    assert_eq!(format_size(2 * 1000 * 1000 * 1000), "2.00 GB");

    assert_eq!(
        format_progress(120 * 1000 * 1000, 573 * 1000 * 1000),
        "120 / 573 MB"
    );
    assert_eq!(
        format_progress(500 * 1000 * 1000, 2 * 1000 * 1000 * 1000),
        "0.50 / 2.00 GB"
    );
}

#[test]
fn insufficient_disk_space_returns_clear_error() {
    let required = required_disk_bytes(600 * 1024 * 1024, 25 * 1024 * 1024);
    let err = check_disk_space_against(100 * 1024 * 1024, required).unwrap_err();
    assert!(err.contains("空き容量が不足"));
    assert!(check_disk_space_against(required, required).is_ok());
}

#[tokio::test]
async fn interrupted_network_download_fails_and_is_not_treated_as_installed() {
    use tokio::net::TcpListener;

    let root = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(root.path().join("config"), root.path().join("local"));
    std::fs::create_dir_all(paths.models_dir()).unwrap();
    let partial = tempfile::NamedTempFile::new_in(paths.models_dir())
        .unwrap()
        .into_temp_path();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let _ = socket.read(&mut [0_u8; 2048]).await.unwrap();
        // Send only 4 bytes out of 1000 and abruptly close the connection.
        let _ = socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nGGUF")
            .await;
        drop(socket);
    });

    let client = Client::new();
    let progress = tokio::sync::mpsc::unbounded_channel().0;
    let (_tx, rx) = watch::channel(false);
    let mut cancellation = Cancellation(rx);
    let err = download(
        &client,
        url,
        &partial,
        DownloadIntegrity {
            size: 1000,
            sha256: &"a".repeat(64),
        },
        "model",
        &progress,
        &mut cancellation,
    )
    .await
    .unwrap_err();
    assert!(err.contains("中断"));
    drop(partial);
    assert!(local_models_list(&paths).unwrap().is_empty());
    assert_eq!(paths.models_dir().read_dir().unwrap().count(), 0);
    server.await.unwrap();
}

#[test]
fn truncated_or_metadata_only_model_files_are_never_treated_as_installed() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path().join("config"), dir.path().join("local"));
    std::fs::create_dir_all(paths.models_dir()).unwrap();
    let id = "c".repeat(64);
    let model = InstalledModel {
        id: id.clone(),
        repo: PRIMARY_LOCAL_MODEL_REPO.into(),
        file: "plamo-3-translate-0.8b-Q4_K_M.gguf".into(),
        size: 1000,
        profile: Profile::Plamo,
    };
    let path = model_path(&paths.models_dir(), &id);
    std::fs::write(
        path.with_extension("json"),
        serde_json::to_vec(&model).unwrap(),
    )
    .unwrap();
    // Write only partial bytes (< 1000).
    std::fs::write(&path, b"GGUFpartial").unwrap();

    assert!(read_model(&paths.models_dir(), &id).is_err());
    assert!(local_models_list(&paths).unwrap().is_empty());
}

#[cfg(windows)]
#[test]
fn runtime_publish_recovers_from_broken_existing_runtime_dir() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let broken = root.join("llama-b12758");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join("partial.tmp"), b"broken").unwrap();
    assert!(!runtime::is_installed(root));

    let staged = tempfile::tempdir_in(root).unwrap();
    std::fs::write(staged.path().join("llama-server.exe"), b"binary").unwrap();
    runtime::publish(root, Some(staged)).unwrap();

    assert!(runtime::is_installed(root));
    assert!(!broken.join("partial.tmp").exists());
}
