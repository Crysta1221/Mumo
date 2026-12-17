use super::*;
use crate::test_http::{Response, serve};

static TEST_INSTALL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[test]
fn catalog_contains_base_and_seven_optional_packs() {
    assert_eq!(BASE_FILES.len(), 3);
    assert!(BASE_FILES[0].sha256.is_some());
    assert!(BASE_FILES[1].sha256.is_some());
    assert!(BASE_FILES[2].sha256.is_none());
    let ids: Vec<_> = OPTIONAL_PACKS.iter().map(|p| p.id).collect();
    assert_eq!(
        ids,
        [
            "korean",
            "cyrillic",
            "arabic",
            "th",
            "devanagari",
            "ta",
            "te"
        ]
    );
    assert!(INPAINT_FILE.sha256.is_some());
    assert_eq!(approx_ocr_bytes(INPAINT_PACK_ID), INPAINT_FILE.approx_bytes);
}

#[test]
fn inpaint_status_and_removal_track_inpaint_onnx() {
    let root = tempfile::tempdir().unwrap();
    let initial = status_in(root.path());
    assert!(!initial.inpaint_installed);
    assert_eq!(initial.inpaint_size_bytes, 0);

    let path = root.path().join(INPAINT_FILE.file);
    std::fs::write(&path, b"fake-inpaint-model").unwrap();
    let installed = status_in(root.path());
    assert!(installed.inpaint_installed);
    assert_eq!(installed.inpaint_size_bytes, 18);

    let after_remove = remove_pack_in(root.path(), INPAINT_PACK_ID).unwrap();
    assert!(!after_remove.inpaint_installed);
    assert_eq!(after_remove.inpaint_size_bytes, 0);
    assert!(!path.exists());
}

#[test]
fn extracts_character_dict_including_yaml_quotes_and_escapes() {
    let sample = "\
Global:
  model_name: cyrillic_PP-OCRv5_mobile_rec
PreProcess:
  transform_ops:
  - KeepKeys:
      keep_keys:
      - image
PostProcess:
  name: CTCLabelDecode
  character_dict:
  - '!'
  - '\"'
  - '#'
  - $
  - ''''
  - '-'
  - \\
  - ᄀ
  - Я
";
    let got = extract_character_dict(sample).unwrap();
    assert_eq!(got, "!\n\"\n#\n$\n'\n-\n\\\nᄀ\nЯ\n");
}

#[test]
fn rejects_inference_yml_without_character_dict() {
    let missing = "Global:\n  model_name: foo\nPostProcess:\n  name: CTCLabelDecode\n";
    assert!(extract_character_dict(missing).is_err());
}

#[tokio::test]
async fn installs_and_removes_base_and_optional_packs_and_detects_sha_mismatch() {
    let _install_guard = TEST_INSTALL_LOCK.lock().await;
    let root = tempfile::tempdir().unwrap();
    let det = b"det-bytes";
    let rec = b"rec-bytes";
    let dict = b"a\nb\n";
    let det_sha: &'static str = Box::leak(crate::hex_lower(&Sha256::digest(det)).into_boxed_str());
    let rec_sha: &'static str = Box::leak(crate::hex_lower(&Sha256::digest(rec)).into_boxed_str());

    let (base_url, server) = serve(vec![
        Response {
            status: "200 OK",
            content_type: "application/octet-stream",
            extra_headers: String::new(),
            body: det.to_vec(),
        },
        Response {
            status: "200 OK",
            content_type: "application/octet-stream",
            extra_headers: String::new(),
            body: rec.to_vec(),
        },
        Response {
            status: "200 OK",
            content_type: "text/plain",
            extra_headers: String::new(),
            body: dict.to_vec(),
        },
        // Second install attempt with wrong sha
        Response {
            status: "200 OK",
            content_type: "application/octet-stream",
            extra_headers: String::new(),
            body: b"corrupted".to_vec(),
        },
    ])
    .await;

    let plans = vec![
        PlannedDownload {
            url: Url::parse(&format!("{base_url}/det")).unwrap(),
            target_name: BASE_DET_FILE.into(),
            sha256: Some(det_sha),
            approx_bytes: det.len() as u64,
            extract_dict_from_yml: false,
        },
        PlannedDownload {
            url: Url::parse(&format!("{base_url}/rec")).unwrap(),
            target_name: BASE_REC_FILE.into(),
            sha256: Some(rec_sha),
            approx_bytes: rec.len() as u64,
            extract_dict_from_yml: false,
        },
        PlannedDownload {
            url: Url::parse(&format!("{base_url}/dict")).unwrap(),
            target_name: BASE_DICT_FILE.into(),
            sha256: None,
            approx_bytes: dict.len() as u64,
            extract_dict_from_yml: false,
        },
    ];

    let client = Client::new();
    let progress = tokio::sync::mpsc::unbounded_channel().0;
    let (guard, mut cancel) = InstallGuard::begin(uuid::Uuid::new_v4()).unwrap();
    let status = install_planned(
        &client,
        root.path(),
        plans,
        &progress,
        &guard,
        &mut cancel,
        || (),
    )
    .await
    .unwrap();
    drop(guard);

    assert!(status.base_installed);
    assert!(is_base_installed_in(root.path()));
    assert!(base_paths_in(root.path()).is_some());

    // Verify SHA-256 mismatch fails and leaves directory untouched.
    let bad_dir = tempfile::tempdir().unwrap();
    let bad_plans = vec![PlannedDownload {
        url: Url::parse(&format!("{base_url}/bad")).unwrap(),
        target_name: BASE_DET_FILE.into(),
        sha256: Some(det_sha),
        approx_bytes: 9,
        extract_dict_from_yml: false,
    }];
    let (guard, mut cancel) = InstallGuard::begin(uuid::Uuid::new_v4()).unwrap();
    let err = install_planned(
        &client,
        bad_dir.path(),
        bad_plans,
        &progress,
        &guard,
        &mut cancel,
        || (),
    )
    .await
    .unwrap_err();
    drop(guard);
    assert!(err.contains("SHA-256"), "{err}");
    assert!(!is_base_installed_in(bad_dir.path()));
    assert_eq!(bad_dir.path().read_dir().unwrap().count(), 0);

    let after_remove = remove_pack_in(root.path(), BASE_PACK_ID).unwrap();
    assert!(!after_remove.base_installed);
    assert!(base_paths_in(root.path()).is_none());

    assert_eq!(server.await.unwrap().len(), 4);
}

#[tokio::test]
async fn optional_pack_install_extracts_dict_from_inference_yml() {
    let _install_guard = TEST_INSTALL_LOCK.lock().await;
    let root = tempfile::tempdir().unwrap();
    let yml =
        b"PostProcess:\n  name: CTCLabelDecode\n  character_dict:\n  - \xEA\xB0\x80\n  - ''''\n";
    let (base_url, server) = serve(vec![
        Response {
            status: "200 OK",
            content_type: "application/octet-stream",
            extra_headers: String::new(),
            body: b"fake-onnx".to_vec(),
        },
        Response {
            status: "200 OK",
            content_type: "text/yaml",
            extra_headers: String::new(),
            body: yml.to_vec(),
        },
    ])
    .await;
    let plans = vec![
        PlannedDownload {
            url: Url::parse(&format!("{base_url}/inference.onnx")).unwrap(),
            target_name: "korean_PP-OCRv5_mobile_rec.onnx".into(),
            sha256: None,
            approx_bytes: 9,
            extract_dict_from_yml: false,
        },
        PlannedDownload {
            url: Url::parse(&format!("{base_url}/inference.yml")).unwrap(),
            target_name: "dict_korean.txt".into(),
            sha256: None,
            approx_bytes: yml.len() as u64,
            extract_dict_from_yml: true,
        },
    ];
    let client = Client::new();
    let progress = tokio::sync::mpsc::unbounded_channel().0;
    let (guard, mut cancel) = InstallGuard::begin(uuid::Uuid::new_v4()).unwrap();
    let status = install_planned(
        &client,
        root.path(),
        plans,
        &progress,
        &guard,
        &mut cancel,
        || (),
    )
    .await
    .unwrap();
    drop(guard);

    let korean = status.packs.iter().find(|p| p.id == "korean").unwrap();
    assert!(korean.installed);
    assert_eq!(
        std::fs::read_to_string(root.path().join("dict_korean.txt")).unwrap(),
        "가\n'\n"
    );
    assert_eq!(installed_pack_paths_in(root.path()).len(), 1);
    assert_eq!(server.await.unwrap().len(), 2);
}

#[tokio::test]
async fn cancellation_cleans_up_temp_files_and_releases_slot() {
    let _install_guard = TEST_INSTALL_LOCK.lock().await;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        time::timeout,
    };

    let id = uuid::Uuid::new_v4();
    let (guard, mut cancellation) = InstallGuard::begin(id).unwrap();
    let root = tempfile::tempdir().unwrap();
    let temp = NamedTempFile::new_in(root.path()).unwrap().into_temp_path();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let _ = socket.read(&mut [0_u8; 2048]).await.unwrap();
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4096\r\n\r\nONNX")
            .await
            .unwrap();
        std::future::pending::<()>().await;
    });

    let client = Client::new();
    let progress = tokio::sync::mpsc::unbounded_channel().0;
    let cancel_after_write = async {
        while std::fs::metadata(&temp).unwrap().len() == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(!snapshot_ocr_cancel(uuid::Uuid::nil()));
        assert!(snapshot_ocr_cancel(id));
    };

    let plan = PlannedDownload {
        url,
        target_name: BASE_DET_FILE.to_owned(),
        sha256: None,
        approx_bytes: 4096,
        extract_dict_from_yml: false,
    };
    let mut total_estimate = plan.approx_bytes;
    let (result, ()) = timeout(Duration::from_secs(5), async {
        tokio::join!(
            download_one(
                &client,
                &plan,
                &temp,
                PackProgress {
                    file_index: 1,
                    file_count: 1,
                    received_before: 0,
                    total_estimate: &mut total_estimate,
                    sender: &progress,
                },
                &mut cancellation,
            ),
            cancel_after_write
        )
    })
    .await
    .unwrap();

    assert_eq!(result.unwrap_err(), CANCELLED);
    assert!(guard.commit(&cancellation).is_err());
    drop(temp);
    assert_eq!(root.path().read_dir().unwrap().count(), 0);
    drop(guard);
    assert!(!snapshot_ocr_cancel(id));
    server.abort();
}

#[test]
fn decodes_yaml_hex_unicode_and_keeps_newline_tokens_single_line() {
    let sample = "\
PostProcess:
  character_dict:
  - \"\\x41\"
  - \"\\xE9\"
  - \"\\U0001F600\"
  - \"\\n\"
  - \"\\r\"
  - \"Z\"
";
    let got = extract_character_dict(sample).unwrap();
    let lines: Vec<_> = got.lines().collect();
    assert_eq!(lines, ["A", "é", "😀", " ", " ", "Z"]);
}

#[tokio::test]
async fn rejects_truncated_content_length_and_sweeps_orphan_temp_files() {
    let _install_guard = TEST_INSTALL_LOCK.lock().await;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join(".tmp_stale"), b"orphan").unwrap();
    assert!(root.path().join(".tmp_stale").exists());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let _ = socket.read(&mut [0_u8; 2048]).await.unwrap();
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 64\r\nConnection: close\r\n\r\nshort")
            .await
            .unwrap();
        let _ = socket.shutdown().await;
    });

    let plans = vec![PlannedDownload {
        url,
        target_name: BASE_DICT_FILE.into(),
        sha256: None,
        approx_bytes: 64,
        extract_dict_from_yml: false,
    }];
    let client = Client::new();
    let progress = tokio::sync::mpsc::unbounded_channel().0;
    let (guard, mut cancel) = InstallGuard::begin(uuid::Uuid::new_v4()).unwrap();
    let err = install_planned(
        &client,
        root.path(),
        plans,
        &progress,
        &guard,
        &mut cancel,
        || (),
    )
    .await
    .unwrap_err();
    drop(guard);

    assert!(
        err.contains("途中で終了") || err.contains("中断されました"),
        "{err}"
    );
    assert!(!root.path().join(".tmp_stale").exists());
    assert!(!root.path().join(BASE_DICT_FILE).exists());
    server.await.unwrap();
}

#[tokio::test]
async fn reservation_can_be_cancelled_before_download_starts() {
    let _lock = TEST_INSTALL_LOCK.lock().await;
    let id = uuid::Uuid::new_v4();
    let reservation = InstallGuard::begin(id).unwrap();
    assert!(snapshot_ocr_cancel(id));
    let (guard, cancellation) = reservation;
    assert_eq!(cancellation.check().unwrap_err(), CANCELLED);
    drop(guard);
    assert!(!snapshot_ocr_cancel(id));
}
