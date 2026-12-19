use super::*;
use crate::test_http::{Response, serve};

fn backend(api_url: String, page_url: String, dir: PathBuf) -> GitHubReleasesBackend {
    GitHubReleasesBackend::with_config(
        api_url,
        page_url,
        github_client(false, Some(Duration::from_secs(10))).unwrap(),
        github_client(false, None).unwrap(),
        dir,
    )
}

fn release_body(tag: &str) -> Vec<u8> {
    serde_json::json!({ "tag_name": tag })
        .to_string()
        .into_bytes()
}

async fn serve_release(
    status: &'static str,
    tag: &str,
) -> (
    String,
    GitHubReleasesBackend,
    tempfile::TempDir,
    tokio::task::JoinHandle<Vec<crate::test_http::Request>>,
) {
    let dir = tempfile::tempdir().unwrap();
    let (url, server) = serve(vec![Response {
        status,
        content_type: "application/json",
        extra_headers: String::new(),
        body: release_body(tag),
    }])
    .await;
    let backend = backend(
        format!("{url}/repos/Crysta1221/mumo/releases/latest"),
        format!("{url}/Crysta1221/mumo/releases"),
        dir.path().to_path_buf(),
    );
    (url, backend, dir, server)
}

#[tokio::test]
async fn reports_newer_release_with_page_url_and_request_conventions() {
    let (url, backend, _dir, server) = serve_release("200 OK", "v0.2.0").await;
    // The trait must stay object-safe so backends can be swapped later.
    let backend: Box<dyn UpdaterBackend> = Box::new(backend);
    let UpdateCheck::Available(update) = backend.check().await.unwrap() else {
        panic!("expected an available update");
    };
    assert_eq!(update.version, "0.2.0");
    assert_eq!(update.notes, None);
    assert_eq!(update.installer, None);
    assert_eq!(
        update.release_url,
        format!("{url}/Crysta1221/mumo/releases/tag/v0.2.0")
    );

    let requests = server.await.unwrap();
    let head = requests[0].head.to_ascii_lowercase();
    assert!(head.contains("user-agent: mumo/"), "{head}");
    assert!(head.contains("application/vnd.github+json"), "{head}");
}

#[tokio::test]
async fn treats_same_older_and_prerelease_tags_as_current() {
    let tags = ["v0.1.0", "v0.0.9", "v0.1.0-beta.1"];
    let dir = tempfile::tempdir().unwrap();
    let (url, server) = serve(
        tags.iter()
            .map(|tag| Response {
                status: "200 OK",
                content_type: "application/json",
                extra_headers: String::new(),
                body: release_body(tag),
            })
            .collect(),
    )
    .await;
    let backend = backend(
        format!("{url}/releases/latest"),
        format!("{url}/releases"),
        dir.path().to_path_buf(),
    );
    for _ in tags {
        assert_eq!(backend.check().await.unwrap(), UpdateCheck::Current);
    }
    assert_eq!(server.await.unwrap().len(), tags.len());
}

#[tokio::test]
async fn unavailable_when_github_has_no_release() {
    let (_url, backend, _dir, server) = serve_release("404 Not Found", "unused").await;
    assert_eq!(backend.check().await.unwrap(), UpdateCheck::Unavailable);
    assert_eq!(server.await.unwrap().len(), 1);
}

#[tokio::test]
async fn errors_on_unparseable_tag() {
    let (_url, backend, _dir, server) = serve_release("200 OK", "nightly").await;
    let error = backend.check().await.unwrap_err();
    assert!(error.contains("読み取れませんでした"), "{error}");
    server.await.unwrap();
}

#[tokio::test]
async fn errors_on_server_failure() {
    let (_url, backend, _dir, server) = serve_release("500 Internal Server Error", "unused").await;
    assert_eq!(backend.check().await.unwrap_err(), REQUEST_ERROR);
    server.await.unwrap();
}

#[tokio::test]
async fn downloads_and_verifies_installer_with_sha256_sidecar() {
    let payload = b"fake-mumo-setup-binary-payload";
    let expected_hash = hex_lower(&Sha256::digest(payload));
    let exe_name = installer_filename("0.2.0");
    let sha_name = checksum_filename("0.2.0");
    let sha_body = format!("{expected_hash}  {exe_name}\n").into_bytes();

    let dir = tempfile::tempdir().unwrap();
    let (url, server) = serve(vec![
        Response {
            status: "200 OK",
            content_type: "text/plain",
            extra_headers: String::new(),
            body: sha_body,
        },
        Response {
            status: "200 OK",
            content_type: "application/octet-stream",
            extra_headers: String::new(),
            body: payload.to_vec(),
        },
    ])
    .await;

    let backend = backend(
        format!("{url}/releases/latest"),
        format!("{url}/releases"),
        dir.path().to_path_buf(),
    );
    let update = AvailableUpdate {
        version: "0.2.0".into(),
        notes: None,
        release_url: format!("{url}/releases/tag/v0.2.0"),
        installer: Some(InstallerAsset {
            name: exe_name.clone(),
            download_url: format!("{url}/{exe_name}"),
            size: Some(payload.len() as u64),
            sha256_url: Some(format!("{url}/{sha_name}")),
            digest_sha256: None,
        }),
    };

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let staged = backend.download_update(&update, tx).await.unwrap();
    assert_eq!(staged.version, "0.2.0");
    assert_eq!(staged.path, dir.path().join(&exe_name));
    assert_eq!(fs::read(&staged.path).unwrap(), payload);

    let mut last = None;
    while let Ok(p) = rx.try_recv() {
        last = Some(p);
    }
    assert_eq!(
        last,
        Some(DownloadProgress {
            received: payload.len() as u64,
            total: payload.len() as u64
        })
    );
    server.await.unwrap();
}

#[tokio::test]
async fn rejects_corrupted_installer_on_sha256_mismatch() {
    let payload = b"corrupted-binary";
    let wrong_hash = "0".repeat(64);
    let exe_name = installer_filename("0.2.0");

    let dir = tempfile::tempdir().unwrap();
    let (url, server) = serve(vec![Response {
        status: "200 OK",
        content_type: "application/octet-stream",
        extra_headers: String::new(),
        body: payload.to_vec(),
    }])
    .await;

    let backend = backend(
        format!("{url}/releases/latest"),
        format!("{url}/releases"),
        dir.path().to_path_buf(),
    );
    let update = AvailableUpdate {
        version: "0.2.0".into(),
        notes: None,
        release_url: format!("{url}/releases/tag/v0.2.0"),
        installer: Some(InstallerAsset {
            name: exe_name.clone(),
            download_url: format!("{url}/{exe_name}"),
            size: Some(payload.len() as u64),
            sha256_url: None,
            digest_sha256: Some(wrong_hash),
        }),
    };

    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let err = backend.download_update(&update, tx).await.unwrap_err();
    assert_eq!(err, HASH_MISMATCH_ERROR);
    assert!(!dir.path().join(&exe_name).exists());
    assert!(!dir.path().join(format!("{exe_name}.part")).exists());
    server.await.unwrap();
}

#[test]
fn parses_standard_and_bare_sha256_files() {
    let hash = "a".repeat(64);
    let name = installer_filename("0.2.0");
    assert_eq!(
        parse_sha256_file(&format!("{hash}  {name}\n"), &name),
        Some(hash.clone())
    );
    assert_eq!(
        parse_sha256_file(&format!("{hash} *{name}\n"), &name),
        Some(hash.clone())
    );
    assert_eq!(parse_sha256_file(&format!("{hash}\n"), &name), Some(hash));
    assert_eq!(parse_sha256_file("not-a-hash", &name), None);
}
