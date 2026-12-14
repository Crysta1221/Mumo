use super::*;
use mumo_core::paths::AppPaths;
use std::fs;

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

#[test]
fn oauth_provider_file_locks_official_endpoint_and_strips_custom_fields() {
    let file = OnboardingView::build_oauth_provider_file(
        ProviderFile::default(),
        "chatgpt-oauth",
        "ChatGPT",
    );
    assert_eq!(file.base_url, OPENAI_OFFICIAL_BASE_URL);
    assert_eq!(file.kind, "openai");
    assert_eq!(file.extra.get("authMode"), Some(&json!("oauth")));
    assert_eq!(file.extra.get("customHeaders"), Some(&json!([])));
    assert_eq!(file.extra.get("queryParams"), Some(&json!([])));
    assert!(!file.extra.contains_key("authHeaderName"));
    assert!(!file.extra.contains_key("authHeaderPrefix"));
}
