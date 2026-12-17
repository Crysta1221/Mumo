use super::*;
use crate::byok::http::RequestError;
use reqwest::Client;
use reqwest::header::HeaderMap;
use serde_json::{Value, json};

#[test]
fn classifies_models_by_modalities_never_by_name() {
    let openai = "https://api.openai.com/v1";
    assert!(classify_model(ProviderKind::Openai, openai, "gpt-4o-mini", None).text_chat);
    assert!(
        !classify_model(ProviderKind::Openai, openai, "text-embedding-3-small", None).text_chat
    );
    assert!(!classify_model(ProviderKind::Openai, openai, "whisper-1", None).text_chat);

    // Nothing is known about these, so none is chat or ruled out; whatever their name suggests.
    for id in [
        "unlisted-chat-model",
        "text-embedding-9",
        "some-music-generator",
    ] {
        let model = classify_model(ProviderKind::Openai, openai, id, None);
        assert!(
            model.unverified && !model.text_chat && model.source.is_none(),
            "{id}"
        );
    }
    let custom = classify_model(
        ProviderKind::Openai,
        "https://example.com",
        "gpt-4o-mini",
        None,
    );
    assert!(custom.unverified && !custom.text_chat);

    let gemini = "https://generativelanguage.googleapis.com/v1beta";
    let generate = json!({ "supportedGenerationMethods": ["generateContent"] });
    let unlisted = classify_model(
        ProviderKind::Gemini,
        gemini,
        "unlisted-model",
        Some(&generate),
    );
    assert!(unlisted.unverified && !unlisted.text_chat);
    let embed = json!({ "supportedGenerationMethods": ["embedContent"] });
    let embedding = classify_model(
        ProviderKind::Gemini,
        gemini,
        "unlisted-embedding",
        Some(&embed),
    );
    assert!(!embedding.unverified && !embedding.text_chat);

    // Music generation takes text and returns audio and lyrics: neither chat nor speech.
    for id in ["lyria-3-pro-preview", "lyria-3-clip-preview"] {
        let lyria = classify_model(ProviderKind::Gemini, gemini, id, Some(&generate));
        assert!(!lyria.text_chat && !lyria.unverified, "{id}");
        assert_eq!(lyria.output, ["text", "audio"], "{id}");
    }
    // A newer one the catalog has not caught up with stays off until the user decides.
    let newer = classify_model(ProviderKind::Gemini, gemini, "lyria-3.5", Some(&generate));
    assert!(newer.unverified && !newer.text_chat);
}

#[test]
fn speech_uses_explicit_capabilities_and_exact_catalog_entries() {
    let url = "https://generativelanguage.googleapis.com/v1beta";
    let metadata = json!({ "capabilities": { "textToSpeech": true }, "supportedGenerationMethods": ["generateContent"] });
    let speech = classify_model(ProviderKind::Gemini, url, "opaque-id", Some(&metadata));
    assert!(speech.speech_synthesis);
    assert_eq!(speech.output, ["audio"]);
    assert!(!speech.text_chat);

    let music = json!({ "inputModalities": ["text"], "outputModalities": ["audio"] });
    assert!(
        !classify_model(ProviderKind::Gemini, url, "new-tts-name", Some(&music)).speech_synthesis
    );
    assert!(
        !classify_model(
            ProviderKind::Gemini,
            "https://example.com",
            "gemini-2.5-flash-preview-tts",
            None
        )
        .speech_synthesis
    );
    let stored = json!({
        "id": "gemini-2.5-flash-preview-tts",
        "modalities": { "source": "provider", "input": ["text"], "output": ["audio"], "lifecycle": "deprecated" }
    });
    let stored = [stored.into()];
    let reconciled = reconcile_saved_model_modalities(ProviderKind::Gemini, url, &stored);
    let modalities = reconciled[0].as_deref().unwrap();
    assert!(modalities.speech_synthesis());
    assert_eq!(modalities.lifecycle(), Some("deprecated"));
}

#[test]
fn enriches_translation_only_and_fast_models() {
    for (kind, id) in [
        (ProviderKind::Ollama, "plamo-translate:latest"),
        (ProviderKind::Ollama, "translategemma:4b"),
        (ProviderKind::OpenaiCompat, "foo-translate-bar"),
        (
            ProviderKind::OpenaiCompat,
            "mitmul/plamo-2-translate:latest",
        ),
    ] {
        let model = enrich_model(id.to_string(), None, None, kind, "http://localhost:11434");
        assert!(!model.translation_only, "{id}");
    }

    let plamo = enrich_model(
        "mitmul/plamo-2-translate:latest".to_string(),
        None,
        None,
        ProviderKind::Ollama,
        "http://localhost:11434",
    );
    assert!(plamo.translation_only);
    assert_eq!(plamo.capabilities, vec!["translate", "local"]);
    assert_eq!(plamo.recommended_for, vec!["translate"]);

    let flash = enrich_model(
        "gemini-2.5-flash".to_string(),
        Some("Gemini 2.5 Flash".to_string()),
        Some(1_048_576),
        ProviderKind::Gemini,
        "https://generativelanguage.googleapis.com/v1beta",
    );
    assert!(!flash.translation_only);
    assert!(flash.capabilities.contains(&"fast".to_string()));
    assert!(flash.recommended_for.contains(&"quick".to_string()));
    assert_eq!(flash.context_window, Some(1_048_576));
}

#[tokio::test]
async fn model_discovery_preserves_forbidden_response_details() {
    use crate::test_http::{Response, serve};

    let responses = [
        (
            r#"{"error":{"message":"Project must be verified at https://aistudio.google.com/verify?project=123"}}"#,
            "FREE_TIER_VERIFICATION_REQUIRED",
        ),
        (
            r#"{"error":{"details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"SERVICE_DISABLED"}]}}"#,
            "SERVICE_DISABLED",
        ),
        (
            r#"{"error":{"message":"Project access is restricted."}}"#,
            "Project access is restricted.",
        ),
    ];
    let (url, server) = serve(
        responses
            .iter()
            .map(|(body, _)| Response {
                status: "403 Forbidden",
                content_type: "application/json",
                extra_headers: String::new(),
                body: body.as_bytes().to_vec(),
            })
            .collect(),
    )
    .await;
    let client = Client::builder().no_proxy().build().unwrap();
    let headers = HeaderMap::new();
    for (_, expected) in responses {
        let RequestError {
            status, message, ..
        } = ProviderClient {
            client: &client,
            headers: &headers,
            query: &[],
            auth_mode: AuthMode::Default,
        }
        .get_json(&format!("{url}/models"))
        .await
        .unwrap_err();
        assert_eq!(status, Some(reqwest::StatusCode::FORBIDDEN));
        assert!(message.contains(expected), "{message}");
    }
    let requests = server.await.unwrap();
    assert!(
        requests
            .iter()
            .all(|request| request.head.starts_with("GET /models "))
    );
}

#[test]
fn classifies_advertised_and_cached_models_by_input_and_output() {
    let kind = ProviderKind::Gemini;
    let base = "https://generativelanguage.googleapis.com/v1beta";
    let saved = [
        "gemini-3.5-flash-lite",
        "gemini-nano-banana-2.1",
        "gemini-2.5-flash",
        "gemini-2.5-flash-lite",
    ]
    .map(str::to_owned);
    let classified = byok_classify_models(kind, base.to_owned(), saved.to_vec());
    assert!(classified[0].text_chat);
    assert_eq!(classified[1].output, ["image", "text"]);
    assert!(!classified[1].text_chat);
    assert_eq!(classified[2].lifecycle.as_deref(), Some("deprecated"));
    assert!(!classified[2].text_chat);
    assert!(classified[3].text_chat);

    let generate = json!({ "supportedGenerationMethods": ["generateContent"] });
    assert!(classify_model(kind, base, "unknown-generative-model", Some(&generate)).unverified);
    let embed = json!({ "supportedGenerationMethods": ["embedContent"] });
    assert!(!classify_model(kind, base, &saved[0], Some(&embed)).text_chat);

    let example = |input, output, lifecycle| {
        json!({
            "architecture": { "input_modalities": input, "output_modalities": output },
            "lifecycle": lifecycle,
        })
    };
    let classify =
        |data: Value| classify_model(ProviderKind::OpenaiCompat, "", "opaque-id", Some(&data));
    assert!(!classify(example(vec!["text"], vec!["text", "image"], "active")).text_chat);
    assert!(!classify(example(vec!["audio"], vec!["text"], "active")).text_chat);
    assert!(!classify(example(vec!["text"], vec!["text"], "retired")).text_chat);
    let text = classify(example(vec!["text", "image"], vec!["text"], "active"));
    assert!(text.text_chat);
    assert_eq!(text.source, Some("provider"));
}

#[test]
fn oauth_model_discovery_preserves_order_and_marks_list_models_as_text_chat() {
    let raw_items = vec![
        providers::RawModelItem {
            id: "gpt-6.2-sol".into(),
            name: Some("GPT-6.2 Sol".into()),
            context_window: None,
            metadata: json!({ "slug": "gpt-6.2-sol", "display_name": "GPT-6.2 Sol", "visibility": "list" }),
        },
        providers::RawModelItem {
            id: "aaa-second".into(),
            name: Some("AAA Second".into()),
            context_window: None,
            metadata: json!({ "slug": "aaa-second", "display_name": "AAA Second", "visibility": "list" }),
        },
    ];

    let models = build_discovered_models(
        raw_items,
        ProviderKind::Openai,
        AuthMode::OAuth,
        crate::byok::types::OPENAI_OFFICIAL_BASE_URL,
    );
    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    // Server ordering MUST be preserved for OAuth (not alphabetically re-sorted).
    assert_eq!(ids, vec!["gpt-6.2-sol", "aaa-second"]);
    assert_eq!(models[0].name, "GPT-6.2 Sol");
    assert!(models[0].modalities.text_chat);
    assert!(!models[0].modalities.unverified);
    assert!(models[1].modalities.text_chat);
    assert!(!models[1].modalities.unverified);

    // Non-OAuth still sorts alphabetically by ID.
    let sorted = build_discovered_models(
        vec![
            providers::RawModelItem {
                id: "z-model".into(),
                name: None,
                context_window: None,
                metadata: json!({ "id": "z-model" }),
            },
            providers::RawModelItem {
                id: "a-model".into(),
                name: None,
                context_window: None,
                metadata: json!({ "id": "a-model" }),
            },
        ],
        ProviderKind::Openai,
        AuthMode::Default,
        crate::byok::types::OPENAI_OFFICIAL_BASE_URL,
    );
    let sorted_ids: Vec<&str> = sorted.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(sorted_ids, vec!["a-model", "z-model"]);
}

#[test]
fn gemini_generation_support_survives_save_and_reconciliation() {
    let kind = ProviderKind::Gemini;
    let base = "https://generativelanguage.googleapis.com/v1beta";
    let raw = [
        ("antigravity-preview-05-2026", Some("createInteraction")),
        ("new-embedding", Some("embedContent")),
        ("no-methods-available", None),
        ("unlisted-chat", Some("generateContent")),
    ]
    .map(|(id, method)| providers::RawModelItem {
        id: id.into(),
        name: None,
        context_window: None,
        metadata: method.map_or(
            Value::Null,
            |method| json!({"supportedGenerationMethods": [method]}),
        ),
    });
    let models = build_discovered_models(Vec::from(raw), kind, AuthMode::Default, base);
    let json = serde_json::to_string(
        &models
            .into_iter()
            .map(ProviderModel::from)
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let stored = serde_json::from_str::<Vec<ProviderModel>>(&json).unwrap();
    let reconciled = reconcile_saved_model_modalities(kind, base, &stored);
    let agent = reconciled[0].as_deref().unwrap();
    assert!(!agent.generation_supported());
    assert_eq!(agent.lifecycle(), Some("retired"));
    let embedding = reconciled[1].as_deref().unwrap();
    assert!(!embedding.generation_supported());
    assert!(!embedding.unverified());
    for i in [2, 3] {
        let chat = reconciled[i].as_deref().unwrap();
        assert!(chat.generation_supported());
        assert!(chat.unverified());
    }
}

#[test]
fn lifecycle_without_modality_metadata_survives_save() {
    let kind = ProviderKind::Gemini;
    let base = "https://generativelanguage.googleapis.com/v1beta";
    let raw = vec![providers::RawModelItem {
        id: "new-deprecated-model".into(),
        name: None,
        context_window: None,
        metadata: json!({"status":"deprecated","supportedGenerationMethods":["generateContent"]}),
    }];
    let models = build_discovered_models(raw, kind, AuthMode::Default, base);
    let saved: Vec<_> = models.into_iter().map(ProviderModel::from).collect();
    let reconciled = reconcile_saved_model_modalities(kind, base, &saved);
    assert_eq!(
        reconciled[0].as_deref().unwrap().lifecycle(),
        Some("deprecated")
    );
}
