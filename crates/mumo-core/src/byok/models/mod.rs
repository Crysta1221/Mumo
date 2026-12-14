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
mod tests;
