use super::*;
use mumo_core::byok::types::AuthMode;
use serde_json::json;
use std::fs;
use std::path::PathBuf;

#[test]
fn conversation_history_preserves_message_order_and_only_active_quizzes() {
    let messages: Vec<ChatMessage> = serde_json::from_value(json!([
            {"role":"user", "id":"1", "mode":"talk", "text":"hello"},
            {"role":"assistant","id":"2","mode":"learn","reply":{"type":"quiz","kind":"fill","prompt":"old","answers":["a"],"explain":"","superseded":true}},
            {"role":"assistant","id":"3","mode":"learn","reply":{"type":"quiz","kind":"fill","prompt":"current","answers":["b"],"explain":""}},
            {"role":"assistant","id":"4","mode":"talk","reply":{"type":"answer","markdown":"next"}}
        ])).unwrap();
    let history = conversation_history(&messages);
    assert_eq!(history.len(), 3);
    assert_eq!(history[0].text, "hello");
    assert!(history[1].text.contains("current"));
    assert_eq!(history[2].text, "next");
}

fn temp_paths(suffix: &str) -> (PathBuf, AppPaths) {
    let root =
        std::env::temp_dir().join(format!("mumo-turn-config-{suffix}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let paths = AppPaths::new(root.join("config"), root.join("local"));
    (root, paths)
}

#[test]
fn local_model_label_strips_dirs_and_gguf() {
    assert_eq!(
        local_model_label("gguf/plamo-3-translate-2b-Q4_K_M.GGUF"),
        "plamo-3-translate-2b-Q4_K_M"
    );
    assert_eq!(local_model_label("nested\\model.gguf"), "model");
    assert_eq!(local_model_label("plain-name"), "plain-name");
}

#[test]
fn merged_provider_ids_includes_disk_providers_missing_from_settings() {
    let (root, paths) = temp_paths("merge");
    let store = ProviderStore::new(&paths);
    let openai = ProviderFile::new(
        "openai".into(),
        "OpenAI".into(),
        "openai".into(),
        "https://api.openai.com/v1".into(),
    );
    let ollama = ProviderFile::new(
        "ollama".into(),
        "Ollama".into(),
        "ollama".into(),
        "http://localhost:11434".into(),
    );
    store.save(&openai).expect("save openai");
    store.save(&ollama).expect("save ollama");

    let mut settings = SettingsFile::default();
    settings
        .extra
        .insert("providerIds".into(), json!(["openai"]));
    let merged = merged_provider_ids(&store, &settings);
    assert_eq!(merged, vec!["openai".to_string(), "ollama".to_string()]);
    let _ = fs::remove_dir_all(root);
}

fn discovery(ids: &[&str]) -> FetchModelsResult {
    FetchModelsResult {
        models: ids
            .iter()
            .map(|id| mumo_core::byok::types::DiscoveredModel {
                id: (*id).into(),
                name: format!("Fresh {id}"),
                capabilities: Vec::new(),
                recommended_for: Vec::new(),
                translation_only: false,
                context_window: Some(4096),
                modalities: Default::default(),
            })
            .collect(),
        latency_ms: 0,
    }
}

#[test]
fn discovery_preserves_order_and_appends_manual_only_ids_once() {
    let saved = [
        json!({"id": "old"}),
        json!({"id": "local-b", "manual": true}),
        json!({"id": "shared", "name": "Old", "manual": true, "custom": 3}),
        json!({"id": "local-a", "manual": true}),
        json!({"id": "local-b", "manual": true}),
    ];
    let refreshed = discovery(&["z", "shared", "a", "shared"]);
    let models = merge_discovered_models(&saved, Ok(refreshed.clone())).unwrap();
    let ids: Vec<_> = models.iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["z", "shared", "a", "local-b", "local-a"]);
    assert_eq!(models[1]["name"], "Fresh shared");
    assert_eq!(models[1]["contextWindow"], 4096);
    assert_eq!(models[1]["manual"], true);
    assert_eq!(models[1]["custom"], 3);
    assert_eq!(
        merge_discovered_models(&models, Ok(refreshed)).unwrap(),
        models
    );
}

#[test]
fn rediscovered_manual_model_stays_selectable_unless_explicitly_disabled() {
    let mut provider = ProviderFile::new(
        "ollama".into(),
        "Ollama".into(),
        "ollama".into(),
        "http://localhost:11434".into(),
    );
    let saved = [json!({"id": "custom-local", "manual": true})];
    provider.models = merge_discovered_models(&saved, Ok(discovery(&["custom-local"]))).unwrap();
    let choices = provider_models(&provider);
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].reference, "ollama:custom-local");
    provider
        .extra
        .insert("disabledModelIds".into(), json!(["custom-local"]));
    assert!(provider_models(&provider).is_empty());
}

#[test]
fn discovery_does_not_replace_a_catalog_on_empty_or_failed_fetch() {
    let saved = [
        json!({"id": "cached"}),
        json!({"id": "pinned", "manual": true}),
    ];
    let empty = merge_discovered_models(&saved, Ok(discovery(&[]))).unwrap_err();
    let first = merge_discovered_models(&[], Ok(discovery(&[]))).unwrap_err();
    assert_ne!(empty, first);
    let offline = merge_discovered_models(&saved, Err("offline".into())).unwrap_err();
    assert_eq!(offline, "offline");
}

#[test]
fn fetch_models_input_tolerates_null_optional_fields() {
    let mut provider = ProviderFile::new(
        "lmstudio".into(),
        "LM Studio".into(),
        "openai_compat".into(),
        "http://localhost:1234/v1".into(),
    );
    provider.extra.insert("authMode".into(), Value::Null);
    provider.extra.insert("authHeaderName".into(), Value::Null);
    provider
        .extra
        .insert("authHeaderPrefix".into(), Value::Null);
    provider.extra.insert("customHeaders".into(), Value::Null);
    provider.extra.insert("queryParams".into(), Value::Null);

    let input = fetch_models_input(&provider).expect("fetch_models_input must ignore null fields");
    assert_eq!(input.provider_id, "lmstudio");
    assert_eq!(input.kind, ProviderKind::OpenaiCompat);
    assert_eq!(input.auth_mode, AuthMode::Default);
    assert!(input.custom_headers.is_empty());
    assert!(input.query_params.is_empty());
}

#[test]
fn load_models_reclassifies_legacy_manual_and_plamo_ollama_models() {
    let (root, paths) = temp_paths("reclassify");
    let store = ProviderStore::new(&paths);

    let mut ollama = ProviderFile::new(
        "ollama".into(),
        "Ollama".into(),
        "ollama".into(),
        "http://localhost:11434".into(),
    );
    ollama.models = vec![
        json!({ "id": "mitmul/plamo-2-translate:latest", "name": "PLaMo 2" }),
        json!({ "id": "qwen3:8b", "name": "Qwen 3 8B" }),
        json!({ "id": "custom-local", "name": "Custom Local", "manual": true }),
    ];
    ollama
        .extra
        .insert("enabledModelIds".into(), json!(["qwen3:8b"]));
    ollama.extra.insert("authMode".into(), Value::Null);
    store.save(&ollama).expect("save ollama");

    let mut openai = ProviderFile::new(
        "openai".into(),
        "OpenAI".into(),
        "openai".into(),
        "https://api.openai.com/v1".into(),
    );
    openai.models = vec![json!({ "id": "gpt-4o-mini", "name": "GPT-4o mini" })];
    store.save(&openai).expect("save openai");

    let mut settings = SettingsFile::default();
    settings
        .extra
        .insert("providerIds".into(), json!(["openai"]));
    let models = load_models(&paths, &settings);

    let refs: Vec<_> = models.iter().map(|m| m.reference.as_str()).collect();
    assert!(
        refs.contains(&"openai:gpt-4o-mini"),
        "legacy OpenAI model should be reclassified from catalog: {refs:?}"
    );
    assert!(
        refs.contains(&"ollama:mitmul/plamo-2-translate:latest"),
        "Ollama PLaMo should classify as catalog translation-only: {refs:?}"
    );
    assert!(
        refs.contains(&"ollama:qwen3:8b"),
        "enabled unverified Ollama model should load: {refs:?}"
    );
    assert!(
        refs.contains(&"ollama:custom-local"),
        "manual Ollama model should load: {refs:?}"
    );

    let plamo = models
        .iter()
        .find(|m| m.reference == "ollama:mitmul/plamo-2-translate:latest")
        .expect("plamo");
    assert!(plamo.target.translation_only);
    assert!(!plamo.usable_in(Mode::Talk));
    assert!(plamo.usable_in(Mode::Translate));
    let _ = fs::remove_dir_all(root);
}
