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
