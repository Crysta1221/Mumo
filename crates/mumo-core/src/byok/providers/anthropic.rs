//! Anthropic Messages API: Anthropic and Anthropic-compatible gateways.

use serde_json::{Value, json};

use super::{Prompt, RawModelItem, openai::parse_openai_models};
use crate::byok::{PreparedTarget, http::ProviderClient, stream::StreamItem, types::ProviderKind};

/// Anthropic's latest API version. It removes `temperature`, `top_p` and `top_k`: a request that sends one is a 400.
pub(super) const ANTHROPIC_VERSION: &str = "2026-10-21";
/// What a gateway that speaks Anthropic's protocol is asked for: it may not know the latest version, and this one still
/// takes `temperature`.
pub(super) const ANTHROPIC_COMPAT_VERSION: &str = "2023-06-01";

pub(super) fn urls(kind: ProviderKind, base: &str, path: &str) -> (String, Option<String>) {
    let base = base.trim_end_matches('/');
    if base.ends_with("/v1") {
        return (format!("{base}/{path}"), None);
    }
    let fallback = (kind == ProviderKind::AnthropicCompat).then(|| format!("{base}/{path}"));
    (format!("{base}/v1/{path}"), fallback)
}

pub(super) fn body(
    target: &PreparedTarget,
    prompt: &Prompt<'_>,
    temperature: Option<f32>,
    stream: bool,
) -> Value {
    let mut body = json!({
        "model": target.model,
        "max_tokens": 4096,
        "messages": [{ "role": "user" }],
    });
    body["messages"][0]["content"] = if let Some(file) = prompt.attachment {
        json!([
            {"type": "text", "text": prompt.user},
            {"type": if file.is_pdf() { "document" } else { "image" }, "source": {
                "type": "base64", "media_type": file.mime_type, "data": file.data
            }}
        ])
    } else {
        prompt.user.into()
    };
    if stream {
        body["stream"] = true.into();
    }
    if !prompt.system.trim().is_empty() {
        body["system"] = prompt.system.into();
    }
    if let Some(temp) = temperature {
        body["temperature"] = json!(temp);
    }
    body
}

pub(super) fn text(val: &Value) -> Result<String, String> {
    val.get("content")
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
        .ok_or_else(|| "Anthropic の応答テキストが見つかりませんでした。".to_string())
}

pub(super) fn stream_item(val: &Value) -> StreamItem {
    match val.get("type").and_then(Value::as_str) {
        Some("message_stop") => StreamItem::Done,
        Some("content_block_delta")
            if val.pointer("/delta/type").and_then(Value::as_str) == Some("text_delta") =>
        {
            StreamItem::text(
                val.pointer("/delta/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            )
        }
        _ => StreamItem::Skip,
    }
}

pub(super) async fn list_models(
    kind: ProviderKind,
    client: ProviderClient<'_>,
    base_url: &str,
) -> Result<Vec<RawModelItem>, String> {
    let (url, fallback) = urls(kind, base_url, "models?limit=100");
    let value = client.models_json(&url, fallback.as_deref()).await?;
    let models = parse_anthropic_models(&value);
    if kind == ProviderKind::AnthropicCompat {
        models.or_else(|_| parse_openai_models(&value))
    } else {
        models
    }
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
