use super::super::*;

#[test]
fn added_presets_are_independent_of_names_status_and_api_kind() {
    let mut saved = ProviderFile::new(
        "chatgpt-oauth-12345678".into(),
        "Personal".into(),
        "openai".into(),
        String::new(),
    );
    saved.enabled = false;
    saved.set_preset_id("chatgpt-oauth");
    let files = [saved];
    let chatgpt = PRIMARY_PRESETS[1];
    let openai = OTHER_PRESETS
        .iter()
        .find(|preset| preset.preset_id == "openai")
        .unwrap();
    assert_eq!(chatgpt.existing(&files), Some(&files[0]));
    assert!(openai.existing(&files).is_none());
    assert!(chatgpt.existing(&[]).is_none());
}

#[test]
fn new_connections_check_stored_presets_but_gateways_get_distinct_ids() {
    let root = std::env::temp_dir().join(format!("mumo-preset-{}", Uuid::new_v4()));
    let store = ProviderStore::new(&AppPaths::new(root.clone(), root.clone()));
    let mut saved = ProviderFile::new(
        "openai-12345678".into(),
        "Renamed".into(),
        "openai".into(),
        String::new(),
    );
    saved.set_preset_id("openai");
    store.save(&saved).unwrap();
    assert!(ProviderPreset::resolve_id(&store, "openai", None).is_err());
    assert_eq!(
        ProviderPreset::resolve_id(&store, "chatgpt-oauth", None).unwrap(),
        "chatgpt-oauth"
    );
    let gateway = ProviderPreset::resolve_id(&store, "gateway", None).unwrap();
    saved.id = gateway.clone();
    saved.set_preset_id("gateway");
    store.save(&saved).unwrap();
    let next = ProviderPreset::resolve_id(&store, "gateway", None).unwrap();
    assert_ne!(gateway, next);
    assert_eq!(
        ProviderPreset::resolve_id(&store, "gateway", Some(gateway.clone())).unwrap(),
        gateway
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn only_gateway_and_local_models_remain_addable() {
    for preset in presets::PRESETS {
        let file = ProviderFile::new(
            preset.preset_id.into(),
            "Renamed".into(),
            String::new(),
            String::new(),
        );
        assert_eq!(
            preset.existing(&[file]).is_none(),
            matches!(preset.preset_id, "gateway" | "mumo-local"),
            "{}",
            preset.preset_id,
        );
    }
}

#[test]
fn primary_presets_contain_exact_three_main_options() {
    let ids: Vec<&str> = PRIMARY_PRESETS.iter().map(|p| p.preset_id).collect();
    assert_eq!(ids, vec!["gemini", "chatgpt-oauth", "mumo-local"]);
    assert_eq!(PRIMARY_PRESETS[1].default_auth_mode, AuthMode::OAuth);
    assert_eq!(PRIMARY_PRESETS[1].default_url, OPENAI_OFFICIAL_BASE_URL);
    assert_eq!(PRIMARY_PRESETS[2].kind, ProviderKind::ManagedLocal);
}

#[test]
fn other_presets_keep_ollama_lmstudio_and_gateway_accessible() {
    let ids: Vec<&str> = OTHER_PRESETS.iter().map(|p| p.preset_id).collect();
    assert!(ids.contains(&"openai"));
    assert!(ids.contains(&"anthropic"));
    assert!(ids.contains(&"ollama"));
    assert!(ids.contains(&"lmstudio"));
    assert!(ids.contains(&"gateway"));
    let anthropic = OTHER_PRESETS
        .iter()
        .find(|p| p.preset_id == "anthropic")
        .unwrap();
    assert_eq!(anthropic.default_url, "https://api.anthropic.com/v1");
}

#[test]
fn api_key_guide_exposes_official_gemini_and_hides_for_oauth_and_gateway() {
    let gemini = api_key_guide(ProviderKind::Gemini, "gemini").expect("gemini guide");
    assert_eq!(gemini.url, "https://aistudio.google.com/apikey");
    assert!(gemini.is_gemini);

    assert!(api_key_guide(ProviderKind::Openai, "openai").is_some());
    assert!(api_key_guide(ProviderKind::Anthropic, "anthropic").is_some());
    assert!(api_key_guide(ProviderKind::Openai, "chatgpt-oauth").is_none());
    assert!(api_key_guide(ProviderKind::OpenaiCompat, "gateway").is_none());
    assert!(api_key_guide(ProviderKind::Ollama, "ollama").is_none());
}

#[test]
fn saved_presets_keep_their_editor_mode() {
    let mut ids = std::collections::HashSet::new();
    for preset in presets::PRESETS {
        assert!(
            ids.insert(preset.preset_id),
            "duplicate {}",
            preset.preset_id
        );
        assert_eq!(
            presets::saved_is_gateway(preset.preset_id, preset.kind),
            preset.is_gateway,
            "{}",
            preset.preset_id,
        );
    }
    assert!(presets::saved_is_gateway(
        "gateway-old",
        ProviderKind::OpenaiCompat
    ));
    assert!(presets::saved_is_gateway(
        "gateway-old",
        ProviderKind::AnthropicCompat
    ));
}
