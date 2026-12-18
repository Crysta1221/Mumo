use super::*;
use mumo_core::paths::AppPaths;

#[test]
fn no_auth_excludes_hidden_key_from_the_draft() {
    assert_eq!(draft_key(AuthMode::None, "secret"), None);
    assert_eq!(draft_key(AuthMode::Default, "   "), None);
    assert_eq!(
        draft_key(AuthMode::Default, " secret ").as_deref(),
        Some("secret")
    );
}

#[test]
fn oauth_provider_file_locks_official_endpoint_and_strips_custom_fields() {
    let previous = serde_json::from_value(json!({
        "id": "id", "name": "Renamed", "kind": "openai", "baseUrl": "legacy",
        "enabled": false, "models": [], "authHeaderName": "test",
        "authHeaderPrefix": "test", "customHeaders": [{"name": "test", "value":"value"}],
        "queryParams": [{"name": "test", "value":"value"}], "futureSetting": 123,
    }))
    .unwrap();
    let file = oauth_file(
        "id",
        "chatgpt-oauth",
        "ChatGPT",
        Some(&previous),
        SetupMode::Onboarding,
    );
    assert!(file.enabled);
    assert_eq!(file.name, "ChatGPT");
    assert_eq!(file.extra["futureSetting"], 123);
    let edit = oauth_file(
        "id",
        "chatgpt-oauth",
        "ChatGPT",
        Some(&previous),
        SetupMode::Settings,
    );
    assert_eq!(edit.name, "Renamed");
    assert!(!edit.enabled);
    assert_eq!(file.base_url, OPENAI_OFFICIAL_BASE_URL);
    assert_eq!(file.kind, "openai");
    assert_eq!(file.auth_mode(), Some(AuthMode::OAuth));
    let saved = json!(file);
    assert_eq!(saved["customHeaders"], json!([]));
    assert_eq!(saved["queryParams"], json!([]));
    assert!(saved.get("authHeaderName").is_none());
    assert!(saved.get("authHeaderPrefix").is_none());
}

fn draft(key: Option<&str>) -> Draft {
    Draft {
        transport: ProviderTransport::new(
            String::new(),
            ProviderKind::Gemini,
            "https://example.com".into(),
        ),
        key: key.map(str::to_owned),
    }
}

#[test]
fn connection_preflight_distinguishes_stored_keys_and_temporary_overrides() {
    assert_eq!(
        draft(None).validate(false),
        Err(ConnectionFieldError::ApiKey)
    );
    assert!(draft(None).validate(true).is_ok());
    let input = draft(Some("preview")).test_input(None, false).unwrap();
    assert!(input.provider_id.starts_with("draft-"));
    assert_eq!(input.api_key_override.as_deref(), Some("preview"));
    let input = draft(None).test_input(Some("stored"), true).unwrap();
    assert_eq!(input.provider_id, "stored");
    assert!(input.api_key_override.is_none());
    let mut missing_url = draft(Some("test"));
    missing_url.transport.base_url.clear();
    assert_eq!(missing_url.validate(false), Err(ConnectionFieldError::Url));
    assert!(missing_url.test_input(None, false).is_err());
    let mut missing_url = draft(Some("test"));
    for invalid in [
        "https://",
        "localhost:8000",
        "ftp://example.com",
        "https://bad host",
    ] {
        missing_url.transport.base_url = invalid.to_owned();
        assert_eq!(
            missing_url.validate(false),
            Err(ConnectionFieldError::InvalidUrl)
        );
    }
    missing_url.transport.base_url = "http://127.0.0.1:11434/v1".to_owned();
    assert!(missing_url.validate(false).is_ok());
}

#[test]
fn edits_preserve_unknown_fields_and_do_not_embed_the_key() {
    let (mut file, key) = draft(Some("temporary")).into_edit(
        "gemini",
        "Name".into(),
        "gemini",
        None,
        SetupMode::Settings,
    );
    assert_eq!(key.as_deref(), Some("temporary"));
    assert!(!json!(file).to_string().contains("temporary"));
    file.models = vec![mumo_core::storage::ProviderModel::manual_model(
        "manual".into(),
    )];
    file.extra.insert("future".into(), json!(["unchanged"]));
    file.enabled = false;
    let (updated, key) = draft(None).into_edit(
        "gemini",
        "New".into(),
        "gemini",
        Some(&file),
        SetupMode::Settings,
    );
    assert!(!updated.enabled);
    assert_eq!(updated.name, "New");
    assert_eq!(updated.models, file.models);
    assert_eq!(updated.extra, file.extra);
    assert!(key.is_none());
}

#[test]
fn failed_discovery_retains_models_and_cannot_overwrite_a_newer_edit() {
    let root = std::env::temp_dir().join(format!("mumo-discovery-{}", Uuid::new_v4()));
    let store = ProviderStore::new(&AppPaths::new(root.clone(), root.clone()));
    let (mut file, _) =
        draft(None).into_edit("gemini", "Name".into(), "gemini", None, SetupMode::Settings);
    file.models = vec![mumo_core::storage::ProviderModel::manual_model(
        "manual".into(),
    )];
    store.save(&file).unwrap();
    let failure = persist_discovery(
        &store,
        &mut file,
        SetupMode::Settings,
        Err("offline".into()),
    );
    assert_eq!(failure.unwrap_err(), "offline");
    assert_eq!(
        file.connection_status(),
        Some(mumo_core::storage::ProviderConnectionStatus::Failed)
    );
    assert_eq!(file.models.len(), 1);
    assert_eq!(store.load("gemini").unwrap(), file);
    let mut newer = file.clone();
    newer.name = "Edited".into();
    store.save(&newer).unwrap();
    let result = persist_discovery(
        &store,
        &mut file,
        SetupMode::Onboarding,
        Err("offline".into()),
    );
    assert_ne!(result.unwrap_err(), "offline");
    assert_eq!(store.load("gemini").unwrap(), newer);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn registering_an_id_repairs_invalid_entries_without_reordering_or_duplicating() {
    let mut settings = SettingsFile::default();
    settings
        .extra
        .insert("providerIds".into(), json!(["first", 42, "second"]));
    register_provider_id(&mut settings, "first");
    register_provider_id(&mut settings, "third");
    assert_eq!(
        settings.extra["providerIds"],
        json!(["first", "second", "third"])
    );
}
