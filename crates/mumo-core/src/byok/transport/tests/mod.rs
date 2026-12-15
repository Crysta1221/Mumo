use super::*;
use serde_json::json;

#[test]
fn stored_ids_match_serde() {
    for kind in [
        ProviderKind::Openai,
        ProviderKind::OpenaiCompat,
        ProviderKind::Anthropic,
        ProviderKind::AnthropicCompat,
        ProviderKind::Gemini,
        ProviderKind::Groq,
        ProviderKind::Xai,
        ProviderKind::Ollama,
        ProviderKind::ManagedLocal,
    ] {
        assert_eq!(ProviderKind::from_id(kind.id()), Some(kind));
        assert_eq!(json!(kind), kind.id());
    }
    assert_eq!(ProviderKind::from_id("unknown"), None);
}

#[test]
fn file_round_trip_preserves_unrelated_fields_and_handles_legacy_nulls() {
    use serde_json::{Value, from_value};

    let mut file: ProviderFile = from_value(json!({
        "id": "id", "name": "name", "kind": "openai_compat",
        "baseUrl": "https://example.com", "enabled": true, "models": [],
        "presetId": "preset", "authHeaderName": "X-Old", "authMode": null,
        "customHeaders": null, "queryParams": [{"name": "v", "value": "1"}]
    }))
    .unwrap();
    let mut transport = ProviderTransport::from_file(&file).unwrap();
    assert_eq!(transport.auth_mode, AuthMode::Default);
    assert!(transport.custom_headers.is_empty());
    assert_eq!(transport.auth_header_name.as_deref(), Some("X-Old"));
    assert_eq!(transport.query_params[0].value, "1");
    transport.auth_header_name = None;
    transport.auth_mode = AuthMode::Bearer;
    transport.write_to(&mut file);
    assert_eq!(file.preset_id(), Some("preset"));
    let encoded = json!(file);
    assert!(encoded.get("authHeaderName").is_none());
    assert_eq!(encoded["apiKey"], Value::Null);
    assert_eq!(ProviderTransport::from_file(&file), Some(transport.clone()));
    let discovery = transport.clone().fetch_models_input(None);
    let target = transport.target("m".into(), true);
    assert_eq!(discovery.query_params, target.query_params);
    assert_eq!(discovery.auth_mode, target.auth_mode);
    assert!(target.translation_only);
    let mut bad = encoded;
    bad["authMode"] = json!("unknown");
    let bad = from_value(bad).unwrap();
    assert!(ProviderTransport::from_file(&bad).is_none());
}
