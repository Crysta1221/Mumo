use super::*;
use serde_json::json;

#[test]
fn model_rows_cover_the_viewport_without_growing_with_the_catalog() {
    assert_eq!(visible_model_rows(px(-100.), px(420.), 3), 0..3);
    assert_eq!(visible_model_rows(px(700.), px(1120.), 1_000), 8..18);
    assert_eq!(
        visible_model_rows(px(69_650.), px(70_100.), 1_000),
        993..1_000
    );
}

#[test]
fn oauth_provider_preserves_server_model_order() {
    let mut provider = ProviderFile::new(
        "chatgpt-oauth".into(),
        "ChatGPT".into(),
        "openai".into(),
        OPENAI_OFFICIAL_BASE_URL.into(),
    );
    let mut transport = mumo_core::byok::types::ProviderTransport::from_file(&provider).unwrap();
    transport.auth_mode = AuthMode::OAuth;
    transport.write_to(&mut provider);
    provider.models = vec![
        json!({
            "id": "gpt-5.4",
            "name": "GPT-5.4",
            "modalities": { "textChat": true, "source": "siwc", "unverified": false }
        })
        .into(),
        json!({
            "id": "gpt-5.4-mini",
            "name": "GPT-5.4 Mini",
            "modalities": { "textChat": true, "source": "siwc", "unverified": false }
        })
        .into(),
        json!({
            "id": "gpt-4o",
            "name": "GPT-4o",
            "modalities": { "textChat": true, "source": "siwc", "unverified": false }
        })
        .into(),
    ];
    let catalog = ModelCatalog::new(&provider, &HashMap::new());
    let ids: Vec<&str> = catalog.rows.iter().map(|r| r.id.as_ref()).collect();
    assert_eq!(ids, vec!["gpt-5.4", "gpt-5.4-mini", "gpt-4o"]);
}

#[test]
fn cached_gemini_models_distinguish_deprecated_unavailable_and_unverified() {
    let mut provider = ProviderFile::new(
        "gemini-test".into(),
        "Gemini".into(),
        "gemini".into(),
        "https://generativelanguage.googleapis.com/v1beta".into(),
    );
    provider.models = [
        "antigravity-preview-05-2026",
        "gemini-2.5-flash",
        "gemini-2.0-flash",
        "gemini-3.5-flash-lite",
        "new-chat",
    ]
    .into_iter()
    .map(|id| json!({"id": id}).into())
    .collect();
    provider.models.push(
        json!({"id": "new-embedding", "modalities": {
            "generationSupported": false,
        }})
        .into(),
    );
    provider.set_model_flag(ModelFlag::Enabled, "new-embedding", true);
    let catalog = ModelCatalog::new(&provider, &HashMap::new());
    assert_eq!(catalog.rows.len(), 6);
    let row = |id: &str| {
        catalog
            .rows
            .iter()
            .find(|row| row.id.as_ref() == id)
            .unwrap()
    };
    assert_eq!(
        row("gemini-2.5-flash").status,
        Some(ModelStatus::Deprecated)
    );
    assert_eq!(
        row("gemini-2.0-flash").status,
        Some(ModelStatus::Unavailable)
    );
    assert_eq!(
        row("antigravity-preview-05-2026").status,
        Some(ModelStatus::Unavailable)
    );
    let embedding = row("new-embedding");
    assert_eq!(embedding.status, Some(ModelStatus::Unavailable));
    assert!(!embedding.usable && !catalog.flags.enabled(embedding));
    assert!(row("gemini-3.5-flash-lite").status.is_none());
    let unknown = row("new-chat");
    assert!(unknown.status.is_none() && unknown.opt_in && !catalog.flags.enabled(unknown));
}
