mod classify;
pub use classify::gemini_speech_models;

use std::collections::HashSet;
use std::time::Instant;

use crate::byok::http::{
    DISCOVERY_TIMEOUT, build_client, build_query_pairs_for_auth, build_request_headers,
    normalize_base_url, resolve_base_url,
};
use crate::byok::keys::resolve_auth_secret;
use crate::byok::types::{
    AuthMode, ByokErrorKind, ConnectionTestResult, ERROR_PREFIX_MODEL_FETCH_FAILED,
    FetchModelsInput, FetchModelsResult, ModelModalities, ProviderKind, tag_error,
};

use crate::byok::providers::{self};
use classify::{classify_model, enrich_model};

fn build_discovered_models(
    raw_items: Vec<providers::RawModelItem>,
    kind: ProviderKind,
    auth_mode: AuthMode,
    base_url: &str,
) -> Vec<crate::byok::types::DiscoveredModel> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    for item in raw_items {
        let trimmed_id = item.id.trim();
        if trimmed_id.is_empty() {
            continue;
        }
        if !seen.insert(trimmed_id.to_string()) {
            continue;
        }
        let mut model = enrich_model(
            trimmed_id.to_string(),
            item.name,
            item.context_window,
            kind,
            base_url,
        );
        let mut modalities = classify_model(kind, base_url, trimmed_id, Some(&item.metadata));
        // Per OpenAI SIWC models-and-inference spec, models returned with `visibility: "list"` on
        // the ChatGPT OAuth route are directly usable for Responses API inference even if they are
        // newer than our bundled catalog.
        if auth_mode == AuthMode::OAuth
            && item
                .metadata
                .get("visibility")
                .and_then(serde_json::Value::as_str)
                == Some("list")
            && modalities.unverified
        {
            modalities.input = vec!["text".to_string()];
            modalities.output = vec!["text".to_string()];
            modalities.text_chat = true;
            modalities.unverified = false;
            modalities.source = Some("provider");
        }
        model.modalities = modalities;
        models.push(model);
    }
    // Preserve the server's official display ordering for ChatGPT OAuth (SIWC) model catalogs.
    if auth_mode != AuthMode::OAuth {
        models.sort_by(|a, b| a.id.cmp(&b.id));
    }
    models
}

async fn fetch_models_inner(input: &FetchModelsInput) -> Result<FetchModelsResult, String> {
    let started = Instant::now();
    let api_key = resolve_auth_secret(
        &input.provider_id,
        input.kind,
        input.auth_mode,
        input.api_key_override.as_deref(),
    )
    .await?;
    let base_url = resolve_base_url(input.kind, input.auth_mode, &input.base_url)?;
    let headers = build_request_headers(
        input.kind,
        input.auth_mode,
        input.auth_header_name.as_deref(),
        input.auth_header_prefix.as_deref(),
        api_key.as_deref(),
        &input.custom_headers,
    )?;
    let query = build_query_pairs_for_auth(input.auth_mode, &input.query_params);
    let client = build_client(DISCOVERY_TIMEOUT)?;

    let raw_items = providers::list_models(input.kind, &client, &base_url, &headers, &query)
        .await
        .map_err(|err| {
            // Preserve specific auth / usage-limit classifications; tag OAuth 401s as reauth
            // and generic discovery errors as model fetch failures.
            if ByokErrorKind::classify(&err) != ByokErrorKind::Other {
                err
            } else if input.auth_mode == AuthMode::OAuth && err.contains("（401）") {
                tag_error(
                    crate::byok::types::ERROR_PREFIX_OAUTH_REAUTH,
                    "ChatGPT の認証に失敗しました（401）。設定から再サインインしてください。",
                )
            } else {
                tag_error(ERROR_PREFIX_MODEL_FETCH_FAILED, err)
            }
        })?;

    let models = build_discovered_models(raw_items, input.kind, input.auth_mode, &base_url);

    Ok(FetchModelsResult {
        models,
        latency_ms: started.elapsed().as_millis() as u64,
    })
}

pub fn byok_classify_models(
    kind: ProviderKind,
    base_url: String,
    model_ids: Vec<String>,
) -> Vec<ModelModalities> {
    let base_url = normalize_base_url(kind, &base_url).unwrap_or_default();
    model_ids
        .iter()
        .map(|id| classify_model(kind, &base_url, id.trim(), None))
        .collect()
}

/// Reconcile cached provider metadata with the bundled catalog without losing provider fields.
pub fn reconcile_saved_model_modalities(
    kind: ProviderKind,
    base_url: &str,
    models: &[serde_json::Value],
) -> Vec<Option<serde_json::Value>> {
    let base_url = normalize_base_url(kind, base_url).unwrap_or_default();
    models
        .iter()
        .map(|model| {
            let id = model["id"].as_str()?;
            let saved = &model["modalities"];
            if saved["source"] == "provider" {
                if saved["speechSynthesis"].is_boolean() {
                    return Some(saved.clone());
                }
                let mut updated = saved.clone();
                let classified = classify_model(
                    kind,
                    &base_url,
                    id.trim(),
                    Some(&serde_json::json!({ "modalities": saved })),
                );
                if classified.speech_synthesis {
                    updated["speechSynthesis"] = true.into();
                    updated["output"] = serde_json::json!(classified.output);
                    updated["textChat"] = false.into();
                    updated["unverified"] = false.into();
                }
                return Some(updated);
            }
            serde_json::to_value(classify_model(kind, &base_url, id.trim(), Some(model))).ok()
        })
        .collect()
}

pub async fn byok_fetch_models(input: FetchModelsInput) -> Result<FetchModelsResult, String> {
    fetch_models_inner(&input).await
}

pub async fn byok_test_connection(input: FetchModelsInput) -> Result<ConnectionTestResult, String> {
    let started = Instant::now();
    match fetch_models_inner(&input).await {
        Ok(res) => Ok(ConnectionTestResult {
            ok: true,
            latency_ms: res.latency_ms,
            model_count: res.models.len(),
            message: format!("接続成功（{}件のモデルを取得）", res.models.len()),
        }),
        Err(message) => Ok(ConnectionTestResult {
            ok: false,
            latency_ms: started.elapsed().as_millis() as u64,
            model_count: 0,
            message,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::byok::http::send_get_json;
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
            !classify_model(ProviderKind::Gemini, url, "new-tts-name", Some(&music))
                .speech_synthesis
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
        let reconciled = reconcile_saved_model_modalities(ProviderKind::Gemini, url, &[stored]);
        let modalities = reconciled[0].as_ref().unwrap();
        assert_eq!(modalities["speechSynthesis"], true);
        assert_eq!(modalities["lifecycle"], "deprecated");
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
            let (status, message) = send_get_json(&client, &format!("{url}/models"), &headers, &[])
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
}
