use super::*;
use serde_json::json;

use crate::{
    harness::types::{Approach, DetailLevel, LearnKind, LearnLevel},
    storage::Mode,
};

#[test]
fn typed_preferences_read_existing_settings_without_normalizing_saved_data() {
    let existing = json!({
        "__configurate_version__": 3,
        "theme": "light",
        "enterToSend": true,
        "common": {"approach": "直訳", "detail": "詳しく", "glossary": false,
            "autoMode": true, "futureCommon": [null]},
        "translate": {"source": "英語", "target": "日本語", "style": "お任せ",
            "notes": "なし", "preserveTokens": false, "glossary": true,
            "futureTranslate": {"type": "other"}},
        "talk": ["invalid"],
        "learn": {"kind": "特訓", "level": "上級", "readingAid": "あり"},
        "roleModels": {"translate": "fixture:t", "snapshot": "", "talk": 33, "new": "fixture:f"},
        "model": "fixture:default",
        "autoCopy": true,
        "snapshotEnabled": true,
        "snapshotCaptureHotkey": "Alt+T",
        "glossary": [{"source": "Project", "target": "計画", "futureEntry": 4}]
    });
    let settings: SettingsFile = serde_json::from_value(existing.clone()).unwrap();
    assert_eq!(
        settings.common_settings(),
        CommonSettings {
            approach: Approach::Literal,
            detail: DetailLevel::Detailed,
            glossary: false,
            auto_mode: true,
        }
    );
    let translation = settings.mode_settings(Mode::Translate);
    assert_eq!(
        translation.languages(),
        LanguagePair {
            source: "英語",
            target: "日本語"
        }
    );
    assert!(!translation.shows_notes());
    assert!(translation.preserves_tokens());
    assert!(translation.glossary(false));
    assert_eq!(
        settings.mode_settings(Mode::Talk).languages().source,
        "自動判定"
    );
    let learn = settings.mode_settings(Mode::Learn);
    assert_eq!(learn.languages().target, "英語");
    assert_eq!(learn.learn_kind(), LearnKind::Drill);
    assert_eq!(learn.learn_level(), LearnLevel::Advanced);
    assert!(learn.reading_aid());
    let models = settings.model_settings();
    assert_eq!(models.pin(ModelRole::Translate), Some("fixture:t"));
    assert_eq!(models.pin(ModelRole::Snapshot), Some(""));
    assert_eq!(models.pin(ModelRole::Talk), None);
    assert_eq!(models.shared(), Some("fixture:default"));
    assert!(settings.auto_copy());
    assert!(settings.snapshot_settings().enabled);
    assert!(!settings.snapshot_settings().inpaint_enabled);
    assert_eq!(settings.snapshot_settings().capture_hotkey, "Alt+T");
    assert_eq!(settings.snapshot_settings().peek_hotkey, "Ctrl+Alt+Space");
    assert_eq!(settings.glossary_entries()[0].target, "計画");
    assert_eq!(serde_json::to_value(settings).unwrap(), existing);
}

#[test]
fn typed_preference_writes_preserve_unrelated_nested_fields_and_wire_types() {
    let existing = json!({
        "__configurate_version__": 1,
        "theme": "system",
        "enterToSend": false,
        "common": {"approach": "自然", "detail": 17, "extra": null},
        "translate": {"target": "日本語", "notes": "あり", "future": [true]},
        "learn": {"kind": "添削", "level": "初級", "extra": null},
        "talk": null,
        "roleModels": {"translate": "p:a", "futureRole": "p:b"},
        "futureRoot": ["keep"]
    });
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let path = paths.settings_file();
    atomic::write_json(&path, &existing).unwrap();
    let store = SettingsStore::open(&paths).unwrap();
    store
        .patch(|s| {
            s.set_approach(Approach::Literal);
            s.set_glossary_enabled(false);
            s.set_auto_mode(false);
            s.set_languages(
                Mode::Translate,
                LanguagePair {
                    source: "日本語",
                    target: "英語",
                },
            );
            s.set_mode_option(Mode::Learn, ModeOption::LearnKind, "解説");
            s.set_mode_option(Mode::Learn, ModeOption::LearnLevel, "not a saved choice");
            s.set_role_pin(ModelRole::Translate, None);
            s.set_role_pin(ModelRole::Snapshot, Some("p:c".into()));
            s.set_shared_model("p:d");
            s.set_auto_copy(true);
        })
        .unwrap();
    let mut expected = existing;
    expected["common"]["approach"] = json!("直訳");
    expected["common"]["glossary"] = json!(false);
    expected["common"]["autoMode"] = json!(false);
    expected["translate"]["source"] = json!("日本語");
    expected["translate"]["target"] = json!("英語");
    expected["learn"]["kind"] = json!("解説");
    expected["roleModels"]
        .as_object_mut()
        .unwrap()
        .remove("translate");
    expected["roleModels"]["snapshot"] = json!("p:c");
    expected["model"] = json!("p:d");
    expected["autoCopy"] = json!(true);
    let saved: Value = atomic::read_json(&path).unwrap();
    assert_eq!(saved, expected);
}

#[test]
fn snapshot_language_edit_keeps_its_legacy_minimal_shape() {
    let mut settings = SettingsFile::default();
    let pair = LanguagePair {
        source: "英語",
        target: "日本語",
    };
    settings.set_snapshot_languages(pair);
    assert_eq!(
        settings.extra["translate"],
        json!({"source": "英語", "target": "日本語"})
    );
    settings.extra.insert("translate".into(), Value::Null);
    settings.set_snapshot_languages(pair);
    assert_eq!(settings.extra["translate"], Value::Null);
}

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
