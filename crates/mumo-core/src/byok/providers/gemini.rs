//! Gemini API (generateContent / streamGenerateContent).

use serde_json::{Value, json};

use super::{Prompt, RawModelItem};
use crate::byok::{http::ProviderClient, stream::StreamItem};

pub(super) fn model_name(model: &str) -> &str {
    model.strip_prefix("models/").unwrap_or(model)
}

pub(super) fn body(prompt: &Prompt<'_>, temperature: Option<f32>) -> Value {
    let parts = if let Some(file) = prompt.attachment {
        json!([
            {"text": prompt.user},
            {"inlineData": {"mimeType": file.mime_type, "data": file.data}}
        ])
    } else {
        json!([{"text": prompt.user}])
    };
    let mut body = json!({"contents": [{"role": "user"}]});
    body["contents"][0]["parts"] = parts;
    if !prompt.system.trim().is_empty() {
        body["systemInstruction"] = json!({"parts": [{"text": prompt.system}]});
    }
    if let Some(temp) = temperature {
        body["generationConfig"] = json!({ "temperature": temp });
    }
    body
}

fn answer(val: &Value) -> String {
    val.pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|part| part.get("thought").and_then(Value::as_bool) != Some(true))
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect()
}

pub(super) fn text(val: &Value) -> Result<String, String> {
    let text = answer(val);
    if text.is_empty() {
        Err("Gemini の応答テキストが見つかりませんでした。".into())
    } else {
        Ok(text)
    }
}

pub(super) fn stream_item(val: &Value) -> StreamItem {
    StreamItem::text(answer(val))
}

pub(super) async fn list_models(
    client: ProviderClient<'_>,
    base_url: &str,
) -> Result<Vec<RawModelItem>, String> {
    let url = format!("{base_url}/models");
    let mut params = client.query.to_vec();
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::new();
    loop {
        let val = ProviderClient {
            query: &params,
            ..client
        }
        .get_json(&url)
        .await
        .map_err(|err| err.message)?;
        items.extend(parse_gemini_models(&val)?);
        let Some(token) = val["nextPageToken"].as_str().filter(|t| !t.is_empty()) else {
            return Ok(items);
        };
        if !seen.insert(token.to_owned()) || seen.len() > 100 {
            return Err("Invalid Gemini model pagination".into());
        }
        params.truncate(client.query.len());
        params.push(("pageToken".into(), token.to_owned()));
    }
}

pub(in crate::byok) fn parse_gemini_models(val: &Value) -> Result<Vec<RawModelItem>, String> {
    let arr = val
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(|| "Gemini のモデル一覧形式を解釈できませんでした。".to_string())?;

    let mut items = Vec::with_capacity(arr.len());
    for entry in arr {
        let Some(raw_name) = entry.get("name").and_then(Value::as_str) else {
            continue;
        };
        // Attributed question answering uses a dedicated endpoint, not the text or speech
        // generation APIs supported by Mumo. Keep other unsupported models visible.
        if entry["supportedGenerationMethods"]
            .as_array()
            .is_some_and(|methods| {
                let advertises = |name| methods.iter().any(|method| method.as_str() == Some(name));
                advertises("generateAnswer")
                    && !advertises("generateContent")
                    && !advertises("synthesizeSpeech")
            })
        {
            continue;
        }
        let id = model_name(raw_name);
        let name = entry
            .get("displayName")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let context_window = entry.get("inputTokenLimit").and_then(Value::as_u64);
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
