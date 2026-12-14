use super::*;
use serde_json::json;

#[test]
fn unreadable_or_replaced_settings_block_edits_until_recovered() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let path = paths.settings_file();
    let store = SettingsStore::open(&paths).unwrap();
    store.patch(|s| s.theme = "dark".into()).unwrap();
    let original = store.snapshot();
    for bytes in [b"{broken".as_slice(), br#"{"theme":"new"}"#] {
        std::fs::write(&path, bytes).unwrap();
        assert!(
            store
                .patch_with_cleanup(|s| s.enter_to_send = true, || panic!())
                .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(store.snapshot(), original);
    }
    original.save(&path).unwrap();
    store.patch(|s| s.enter_to_send = true).unwrap();
    assert!(SettingsFile::load(&path).unwrap().enter_to_send);
}

#[test]
fn repeated_corruption_keeps_both_recovery_files() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let path = paths.settings_file();
    for bytes in [b"first", b"other"] {
        atomic::write(&path, bytes).unwrap();
        SettingsStore::open(&paths).unwrap();
    }
    assert_eq!(
        std::fs::read(path.with_extension("json.broken")).unwrap(),
        b"first"
    );
    assert_eq!(
        std::fs::read(path.with_extension("json.broken.1")).unwrap(),
        b"other"
    );
}

#[test]
fn cleanup_error_restores_settings() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.json");
    let store = SettingsStore::start(path.clone(), SettingsFile::default()).unwrap();
    let result = store.patch_with_cleanup(
        |s| s.theme = "dark".into(),
        || Err(io::Error::other("credentials")),
    );
    assert!(result.is_err());
    assert_eq!(store.snapshot().theme, "system");
    assert_eq!(SettingsFile::load(&path).unwrap(), store.snapshot());
}

#[test]
fn failed_patch_keeps_the_previous_snapshot_and_can_be_retried() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.json");
    let store = SettingsStore::start(path.clone(), SettingsFile::default()).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert!(store.patch(|s| s.theme = "dark".into()).is_err());
    assert_eq!(store.snapshot().theme, "system");
    std::fs::remove_dir(&path).unwrap();
    store.patch(|s| s.enter_to_send = true).unwrap();
    let saved = SettingsFile::load(&path).unwrap();
    assert!(saved.enter_to_send);
    assert_eq!(saved.theme, "system");
}

#[test]
fn saves_the_latest_patch_without_losing_unknown_fields() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let path = paths.settings_file();
    let original = json!({
        "__configurate_version__": 2,
        "theme": "system",
        "enterToSend": false,
        "translate": {"source": "自動判定", "futureKey": ["one", null]},
        "unknown": {"flag": true}
    });
    atomic::write_json(&path, &original).unwrap();
    let store = SettingsStore::open(&paths).unwrap();
    store.patch(|s| s.theme = "dark".into()).unwrap();
    store.patch(|s| s.enter_to_send = true).unwrap();
    store.flush().unwrap();
    let actual: Value = atomic::read_json(&path).unwrap();
    let mut expected = original;
    expected["theme"] = json!("dark");
    expected["enterToSend"] = json!(true);
    assert_eq!(actual, expected);
}

#[test]
fn recovers_from_a_corrupt_file_without_losing_it() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let path = paths.settings_file();
    atomic::write(&path, b"{\"theme\": 42, \"enterToSend\": false,").unwrap();

    let store = SettingsStore::open(&paths).unwrap();
    assert_eq!(store.snapshot(), SettingsFile::default());

    // The broken file is kept next to the settings file for manual recovery.
    let backup = PathBuf::from(path.as_os_str()).with_extension("json.broken");
    assert_eq!(
        std::fs::read_to_string(&backup).unwrap(),
        "{\"theme\": 42, \"enterToSend\": false,"
    );
    assert!(!path.exists());

    // The store stays writable and persists changes on top of the defaults.
    store.patch(|s| s.enter_to_send = true).unwrap();
    store.flush().unwrap();
    let saved: Value = atomic::read_json(&path).unwrap();
    assert_eq!(saved["enterToSend"], json!(true));
}
