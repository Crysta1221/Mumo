mod classify;
mod models_dev;
pub use classify::gemini_speech_models;
pub use models_dev::{load_models_dev_cache, refresh_models_dev_catalog};

use std::borrow::Cow;
use std::collections::HashSet;
use std::time::Instant;

use crate::byok::http::{DISCOVERY_TIMEOUT, ProviderClient, build_client, normalize_base_url};
use crate::byok::types::{
    AuthMode, ByokErrorKind, ConnectionTestResult, ERROR_PREFIX_MODEL_FETCH_FAILED,
    FetchModelsInput, FetchModelsResult, ModelModalities, ProviderKind, tag_error,
};

use crate::byok::providers;
use crate::storage::{ProviderModalities, ProviderModel};
#[cfg(test)]
use classify::enrich_model;
use classify::{classify_model, classify_with_catalog, enrich_model_with_modalities};
use models_dev::{CURRENT, Catalog};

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
        let model = enrich_model_with_modalities(
            trimmed_id.to_string(),
            item.name,
            item.context_window,
            kind,
            base_url,
            modalities,
        );
        models.push(model);
    }
    // Preserve the server's official display ordering for ChatGPT OAuth (SIWC) model catalogs.
    if auth_mode != AuthMode::OAuth {
        models.sort_by(|a, b| a.id.cmp(&b.id));
    }
    models
}

async fn fetch_models_inner(input: FetchModelsInput) -> Result<FetchModelsResult, String> {
    let started = Instant::now();
    let (transport, key) = input.split();
    let resolved = transport.resolve(key.as_deref()).await?;
    let client = build_client(DISCOVERY_TIMEOUT)?;
    let provider = ProviderClient {
        client: &client,
        headers: &resolved.headers,
        query: &resolved.query,
        auth_mode: transport.auth_mode,
    };
    let raw_items = providers::list_models(transport.kind, provider, &resolved.base_url)
        .await
        .map_err(|err| {
            if ByokErrorKind::classify(&err) == ByokErrorKind::Other {
                tag_error(ERROR_PREFIX_MODEL_FETCH_FAILED, err)
            } else {
                err
            }
        })?;
    let models = build_discovered_models(
        raw_items,
        transport.kind,
        transport.auth_mode,
        &resolved.base_url,
    );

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

/// Reconcile cached provider metadata with the current catalog without losing provider fields.
pub fn reconcile_saved_model_modalities<'a>(
    kind: ProviderKind,
    base_url: &str,
    models: &'a [ProviderModel],
) -> Vec<Option<Cow<'a, ProviderModalities>>> {
    reconcile_with_catalog(kind, base_url, models, &CURRENT)
}

fn reconcile_with_catalog<'a>(
    kind: ProviderKind,
    base_url: &str,
    models: &'a [ProviderModel],
    supplement: &Catalog,
) -> Vec<Option<Cow<'a, ProviderModalities>>> {
    let base_url = normalize_base_url(kind, base_url).unwrap_or_default();
    models
        .iter()
        .map(|model| {
            let id = model.id()?;
            if let Some(saved) = model
                .modalities()
                .filter(|m| m.source() == Some("provider"))
            {
                if !saved.has_speech_synthesis() {
                    let metadata = serde_json::json!({"modalities": saved});
                    let classified = classify_with_catalog(
                        kind,
                        &base_url,
                        id.trim(),
                        Some(&metadata),
                        supplement,
                        None,
                    );
                    if classified.speech_synthesis {
                        let mut updated = saved.clone();
                        updated.set_speech_synthesis(classified.output);
                        return Some(Cow::Owned(updated));
                    }
                }
                return Some(Cow::Borrowed(saved));
            }
            let mut metadata = model.classification_metadata();
            // Catalog directions are a fallback, not a provider advertisement.
            let mut previous_catalog = None;
            if let Some(modes) = metadata
                .get_mut("modalities")
                .and_then(serde_json::Value::as_object_mut)
            {
                if modes.get("source").and_then(serde_json::Value::as_str) == Some("catalog") {
                    previous_catalog = Some(serde_json::Value::Object(
                        ["input", "output"]
                            .into_iter()
                            .filter_map(|key| {
                                modes.remove(key).map(|value| (key.to_owned(), value))
                            })
                            .collect(),
                    ));
                } else {
                    for key in ["input", "output"] {
                        if modes
                            .get(key)
                            .and_then(serde_json::Value::as_array)
                            .is_some_and(Vec::is_empty)
                        {
                            modes.remove(key);
                        }
                    }
                }
            }
            Some(Cow::Owned(
                classify_with_catalog(
                    kind,
                    &base_url,
                    id.trim(),
                    Some(&metadata),
                    supplement,
                    previous_catalog.as_ref(),
                )
                .into(),
            ))
        })
        .collect()
}

pub async fn byok_fetch_models(input: FetchModelsInput) -> Result<FetchModelsResult, String> {
    fetch_models_inner(input).await
}

pub async fn byok_test_connection(input: FetchModelsInput) -> Result<ConnectionTestResult, String> {
    let started = Instant::now();
    match fetch_models_inner(input).await {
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
