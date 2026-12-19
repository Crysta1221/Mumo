//! OpenAI-style Chat Completions: OpenAI, Groq, xAI and OpenAI-compatible gateways.

use serde_json::{Value, json};

use crate::byok::completion::PreparedTarget;
use crate::byok::http::ProviderClient;
use crate::byok::managed_local::Profile;
use crate::byok::stream::StreamItem;
use crate::byok::types::ProviderKind;

use super::{Prompt, RawModelItem};

fn apply_local_profile_options(target: &PreparedTarget, body: &mut Value) {
    if matches!(target.local_profile, Some(Profile::Plamo)) {
        body["stop"] = json!(["<|plamo:tag|>", "<|plamo:bos|>"]);
    }
    if matches!(target.local_profile, Some(Profile::Index)) {
        body["chat_template_kwargs"] = json!({ "enable_thinking": false });
    }
}

pub(super) fn urls(kind: ProviderKind, base: &str, path: &str) -> (String, Option<String>) {
    let fallback = (kind == ProviderKind::OpenaiCompat && !base.ends_with("/v1"))
        .then(|| format!("{base}/v1/{path}"));
    (format!("{base}/{path}"), fallback)
}

pub(super) fn body(
    target: &PreparedTarget,
    prompt: &Prompt<'_>,
    temperature: Option<f32>,
    stream: bool,
) -> Value {
    let mut body = json!({"model":target.model});
    let content = if let Some(file) = prompt.attachment {
        let mut part = if file.is_pdf() {
            json!({"type": "file", "file": {"filename": file.name}})
        } else {
            json!({"type": "image_url", "image_url": {}})
        };
        if file.is_pdf() {
            part["file"]["file_data"] = file.data_url().into();
        } else {
            part["image_url"]["url"] = file.data_url().into();
        }
        Value::Array(vec![json!({"type": "text", "text": prompt.user}), part])
    } else {
        prompt.user.into()
    };
    body["messages"] = messages(prompt.system, content, None);
    if stream {
        body["stream"] = true.into();
    }
    apply_local_profile_options(target, &mut body);
    if let Some(temp) = temperature {
        body["temperature"] = json!(temp);
    }
    body
}

pub(super) fn stream_item(val: &Value) -> StreamItem {
    StreamItem::text(match val.pointer("/choices/0/delta/content") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect(),
        _ => String::new(),
    })
}

pub(super) async fn list_models(
    kind: ProviderKind,
    client: ProviderClient<'_>,
    base_url: &str,
) -> Result<Vec<RawModelItem>, String> {
    let (url, fallback) = urls(kind, base_url, "models");
    let value = client.models_json(&url, fallback.as_deref()).await?;
    parse_openai_models(&value)
}

pub(in crate::byok) fn extract_openai_text(val: &Value) -> Result<String, String> {
    let content = val
        .pointer("/choices/0/message/content")
        .ok_or_else(|| "応答テキストが見つかりませんでした。".to_string())?;
    if let Some(s) = content.as_str() {
        return Ok(s.to_string());
    }
    if let Some(parts) = content.as_array() {
        let joined: String = parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("");
        if !joined.is_empty() {
            return Ok(joined);
        }
    }
    Err("応答テキストの形式を解釈できませんでした。".to_string())
}

pub(super) fn messages(system: &str, content: Value, images: Option<Value>) -> Value {
    let mut messages = Vec::with_capacity(2);
    if !system.trim().is_empty() {
        messages.push(json!({ "role": "system", "content": system }));
    }
    let mut user = json!({ "role": "user" });
    user["content"] = content;
    if let Some(images) = images {
        user["images"] = images;
    }
    messages.push(user);
    Value::Array(messages)
}

pub(in crate::byok) fn parse_openai_models(val: &Value) -> Result<Vec<RawModelItem>, String> {
    let arr = val
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| val.get("models").and_then(Value::as_array))
        .or_else(|| val.as_array())
        .ok_or_else(|| {
            "モデル一覧の形式を解釈できませんでした。互換エンドポイントか確認してください。"
                .to_string()
        })?;

    let mut items = Vec::with_capacity(arr.len());
    for entry in arr {
        if let Some(visibility) = entry.get("visibility").and_then(Value::as_str)
            && visibility != "list"
        {
            continue;
        }
        let Some(id) = entry
            .get("slug")
            .or_else(|| entry.get("id"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let name = entry
            .get("display_name")
            .or_else(|| entry.get("name"))
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let context_window = entry
            .get("context_length")
            .or_else(|| entry.get("context_window"))
            .and_then(Value::as_u64);
        items.push(RawModelItem {
            id: id.to_string(),
            name,
            context_window,
            metadata: entry.clone(),
        });
    }
    Ok(items)
}

#[cfg(test)]
mod tests;
