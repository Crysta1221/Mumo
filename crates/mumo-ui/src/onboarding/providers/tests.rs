use super::*;
use mumo_core::paths::AppPaths;
use std::fs;

#[test]
fn model_retry_does_not_reuse_a_saved_key_at_a_changed_endpoint() {
    let saved = ProviderFile::new(
        "openai".into(),
        "OpenAI".into(),
        "openai".into(),
        "https://stored.example/v1".into(),
    );
    let mut pending = PendingProvider::from_saved_for_model_retry(&saved);
    assert!(pending.can_retry_models());

    pending.file.base_url = "https://changed.example/v1".into();
    assert!(!pending.can_retry_models());

    // A replacement key supplied as part of that edit is not the saved credential.
    pending.key = Some("fixture-key".into());
    assert!(pending.can_retry_models());
    pending.file.enabled = false;
    assert!(!pending.can_retry_models());
}

#[test]
fn provider_draft_is_invisible_on_disk_until_final_apply() {
    let root =
        std::env::temp_dir().join(format!("mumo-ob-provider-draft-{}", uuid::Uuid::new_v4()));
    let paths = AppPaths::new(root.join("config"), root.join("local"));
    let settings = SettingsStore::open(&paths).unwrap();
    let store = ProviderStore::new(&paths);
    let file = ProviderFile::new(
        "gemini".into(),
        "Gemini".into(),
        "gemini".into(),
        "https://generativelanguage.googleapis.com/v1beta".into(),
    );
    let pending = PendingProvider {
        file,
        previous: None,
        key: None,
    };

    assert!(store.load("gemini").is_err());
    assert!(!settings.snapshot().extra.contains_key("providerIds"));
    pending
        .commit(&paths, &settings, |settings| {
            settings
                .extra
                .insert("onboardingCompleted".into(), serde_json::Value::Bool(true));
        })
        .unwrap();
    assert_eq!(store.load("gemini").unwrap(), pending.file);
    assert_eq!(
        settings.snapshot().extra["providerIds"],
        serde_json::json!(["gemini"])
    );
    assert_eq!(settings.snapshot().extra["onboardingCompleted"], true);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn failed_final_settings_write_rolls_back_new_provider() {
    let root = std::env::temp_dir().join(format!(
        "mumo-ob-provider-rollback-{}",
        uuid::Uuid::new_v4()
    ));
    let paths = AppPaths::new(root.join("config"), root.join("local"));
    let settings = SettingsStore::open(&paths).unwrap();
    let store = ProviderStore::new(&paths);
    let pending = PendingProvider {
        file: ProviderFile::new(
            "gemini".into(),
            "Gemini".into(),
            "gemini".into(),
            "https://generativelanguage.googleapis.com/v1beta".into(),
        ),
        previous: None,
        key: None,
    };

    let concurrent = SettingsFile {
        enter_to_send: true,
        ..SettingsFile::default()
    };
    concurrent.save(&paths.settings_file()).unwrap();
    assert!(
        pending
            .commit(&paths, &settings, |_| unreachable!())
            .is_err()
    );
    assert!(store.load("gemini").is_err());
    assert_eq!(
        SettingsFile::load(&paths.settings_file()).unwrap(),
        concurrent
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn retry_reuses_existing_provider_id_without_duplicating_settings_entry() {
    let root =
        std::env::temp_dir().join(format!("mumo-ob-provider-id-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let paths = AppPaths::new(root.join("config"), root.join("local"));
    let store = ProviderStore::new(&paths);

    let first = ProviderPreset::resolve_id(&store, "gemini", None).unwrap();
    assert_eq!(first, "gemini");

    // Save provider once, then simulate retrying after model fetch failure with saved_provider_id.
    let file = ProviderFile::new(
        first.clone(),
        "Gemini".into(),
        "gemini".into(),
        "https://generativelanguage.googleapis.com/v1beta".into(),
    );
    store.save(&file).expect("save provider");
    assert!(ProviderPreset::resolve_id(&store, "gemini", None).is_err());
    let retry = ProviderPreset::resolve_id(&store, "gemini", Some(first.clone())).unwrap();
    assert_eq!(retry, "gemini");

    // Registering the same provider ID twice must remain deduplicated in settings.extra.
    let mut settings = mumo_core::storage::SettingsFile::default();
    register_provider_id(&mut settings, &first);
    register_provider_id(&mut settings, &retry);
    let ids: Vec<String> = serde_json::from_value(
        settings
            .extra
            .get("providerIds")
            .cloned()
            .unwrap_or_default(),
    )
    .unwrap_or_default();
    assert_eq!(ids, vec!["gemini".to_string()]);

    let _ = fs::remove_dir_all(&root);
}
