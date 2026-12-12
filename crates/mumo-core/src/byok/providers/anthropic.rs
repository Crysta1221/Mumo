//! Anthropic Messages API: Anthropic and Anthropic-compatible gateways.

use reqwest::Client;
use reqwest::header::HeaderMap;
use serde_json::{Value, json};

use crate::byok::completion::PreparedTarget;
use crate::byok::http::{send_get_json, send_post_json};
use crate::byok::stream::{StreamAttempt, StreamFormat};
use crate::byok::types::{CompleteResult, ProviderKind};

use super::RawModelItem;
use super::openai::parse_openai_models;

/// Anthropic's latest API version. It removes `temperature`, `top_p` and `top_k`: a request that sends one is a 400.
pub(super) const ANTHROPIC_VERSION: &str = "2026-10-21";
/// What a gateway that speaks Anthropic's protocol is asked for: it may not know the latest version, and this one still
/// takes `temperature`.
pub(super) const ANTHROPIC_COMPAT_VERSION: &str = "2023-06-01";

pub(super) async fn complete(
    target: &PreparedTarget,
    client: &Client,
    system_prompt: &str,
    user_prompt: &str,
    temperature: Option<f32>,
) -> Result<CompleteResult, String> {
    let mut body = json!({
        "model": target.model,
        "max_tokens": 4096,
        "messages": [{ "role": "user", "content": user_prompt }],
    });
    if !system_prompt.trim().is_empty() {
        body["system"] = json!(system_prompt);
    }
    if let Some(temp) = temperature {
        body["temperature"] = json!(temp);
    }

    let primary_url =
        if target.kind == ProviderKind::AnthropicCompat && !target.base_url.ends_with("/v1") {
            format!("{}/v1/messages", target.base_url)
        } else {
            format!("{}/messages", target.base_url)
        };
    let val =
        match send_post_json(client, &primary_url, &target.headers, &target.query, &body).await {
            Ok(v) => v,
            Err((Some(status), _))
                if target.kind == ProviderKind::AnthropicCompat
                    && status == reqwest::StatusCode::NOT_FOUND
                    && !target.base_url.ends_with("/v1") =>
            {
                let fallback = format!("{}/messages", target.base_url);
                send_post_json(client, &fallback, &target.headers, &target.query, &body)
                    .await
                    .map_err(|(_, msg)| msg)?
            }
            Err((_, msg)) => return Err(msg),
        };
    let text = val
        .get("content")
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter(|p| p.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("")
        })
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Anthropic の応答テキストが見つかりませんでした。".to_string())?;
    let model = val
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(&target.model)
        .to_string();
    Ok(CompleteResult { text, model })
}

pub(super) fn stream_attempts(
    target: &PreparedTarget,
    system_prompt: &str,
    user_prompt: &str,
    temperature: Option<f32>,
) -> Vec<StreamAttempt> {
    let mut body = json!({
        "model": target.model,
        "max_tokens": 4096,
        "stream": true,
        "messages": [{ "role": "user", "content": user_prompt }],
    });
    if !system_prompt.trim().is_empty() {
        body["system"] = json!(system_prompt);
    }
    if let Some(temp) = temperature {
        body["temperature"] = json!(temp);
    }
    let compat_without_v1 =
        target.kind == ProviderKind::AnthropicCompat && !target.base_url.ends_with("/v1");
    let primary = if compat_without_v1 {
        format!("{}/v1/messages", target.base_url)
    } else {
        format!("{}/messages", target.base_url)
    };
    let mut attempts = vec![StreamAttempt {
        url: primary,
        format: StreamFormat::Anthropic,
        body: body.clone(),
        extra_query: Vec::new(),
    }];
    if compat_without_v1 {
        attempts.push(StreamAttempt {
            url: format!("{}/messages", target.base_url),
            format: StreamFormat::Anthropic,
            body,
            extra_query: Vec::new(),
        });
    }
    attempts
}

pub(super) async fn list_models(
    kind: ProviderKind,
    client: &Client,
    base_url: &str,
    headers: &HeaderMap,
    query: &[(String, String)],
) -> Result<Vec<RawModelItem>, String> {
    Ok(match kind {
        ProviderKind::AnthropicCompat => {
            // Anthropic-compatible gateways typically take a root URL without `/v1` and expose `/v1/models`,
            // while some proxies expect `/v1` in the base URL. Try `/v1/models` first when `/v1` is omitted.
            let url = if base_url.ends_with("/v1") {
                format!("{base_url}/models?limit=100")
            } else {
                format!("{base_url}/v1/models?limit=100")
            };
            let val = match send_get_json(client, &url, headers, query).await {
                Ok(v) => v,
                Err((Some(status), _))
                    if status == reqwest::StatusCode::NOT_FOUND && !base_url.ends_with("/v1") =>
                {
                    let fallback_url = format!("{base_url}/models?limit=100");
                    send_get_json(client, &fallback_url, headers, query)
                        .await
                        .map_err(|(_, msg)| msg)?
                }
                Err((_, msg)) => return Err(msg),
            };
            parse_anthropic_models(&val).or_else(|_| parse_openai_models(&val))?
        }
        _ => {
            let url = format!("{base_url}/models?limit=100");
            let val = send_get_json(client, &url, headers, query)
                .await
                .map_err(|(_, msg)| msg)?;
            parse_anthropic_models(&val)?
        }
    })
}

pub(in crate::byok) fn parse_anthropic_models(val: &Value) -> Result<Vec<RawModelItem>, String> {
    let arr = val
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| "Anthropic のモデル一覧形式を解釈できませんでした。".to_string())?;

    let mut items = Vec::with_capacity(arr.len());
    for entry in arr {
        let Some(id) = entry.get("id").and_then(Value::as_str) else {
            continue;
        };
        let name = entry
            .get("display_name")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        items.push(RawModelItem {
            id: id.to_string(),
            name,
            context_window: None,
            metadata: entry.clone(),
        });
    }
    Ok(items)
}
