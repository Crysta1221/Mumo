//! Ollama API (/api/chat), with the OpenAI-compatible /v1 endpoints as a fallback.

use serde_json::{Value, json};

use crate::byok::completion::PreparedTarget;
use crate::byok::http::{DISCOVERY_TIMEOUT, ProviderClient, read_json, send_request};
use crate::byok::stream::StreamItem;

use super::{Prompt, RawModelItem, openai};

pub(super) fn root(base: &str) -> &str {
    base.strip_suffix("/v1").unwrap_or(base)
}

pub(super) fn body(
    target: &PreparedTarget,
    prompt: &Prompt<'_>,
    temperature: Option<f32>,
    stream: bool,
) -> Value {
    let mut body = json!({ "model": target.model, "stream": stream });
    let images = prompt.attachment.map(|file| json!([file.data]));
    body["messages"] = openai::messages(prompt.system, prompt.user.into(), images);
    if let Some(temp) = temperature {
        body["options"] = json!({ "temperature": temp });
    }
    body
}

fn content(val: &Value) -> Option<&str> {
    val.pointer("/message/content").and_then(Value::as_str)
}

pub(super) fn text(val: &Value) -> Result<String, String> {
    content(val)
        .map(str::to_owned)
        .ok_or_else(|| "Ollama の応答テキストが見つかりませんでした。".into())
}

pub(super) fn stream_item(val: &Value) -> StreamItem {
    let text = content(val).unwrap_or_default();
    if text.is_empty() && val.get("done").and_then(Value::as_bool) == Some(true) {
        StreamItem::Done
    } else {
        StreamItem::text(text.into())
    }
}

pub(super) async fn list_models(
    client: ProviderClient<'_>,
    base_url: &str,
) -> Result<Vec<RawModelItem>, String> {
    let root = root(base_url);
    match client.get_json(&format!("{root}/api/tags")).await {
        Ok(val) => {
            let mut items = parse_ollama_tags(&val)?;
            get_ollama_model_details(&mut items, client, root).await;
            Ok(items)
        }
        Err(error) if error.status.is_some() => {
            let value = client
                .get_json(&format!("{root}/v1/models"))
                .await
                .map_err(|err| err.message)?;
            openai::parse_openai_models(&value)
        }
        Err(error) => Err(error.message),
    }
}

async fn get_ollama_model_details(
    items: &mut [RawModelItem],
    client: ProviderClient<'_>,
    root: &str,
) {
    let url = format!("{root}/api/show");
    let auth_mode = client.auth_mode;
    let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
    let mut requests = tokio::task::JoinSet::new();
    for (index, item) in items.iter().enumerate() {
        let request = client.post(&url, &json!({"model": item.id}));
        let permits = permits.clone();
        requests.spawn(async move {
            let _permit = permits.acquire().await.ok()?;
            let response = send_request(request, auth_mode).await.ok()?;
            let details = read_json(response).await.ok()?;
            Some((index, ollama_modalities(&details)?))
        });
    }
    let _ = tokio::time::timeout(DISCOVERY_TIMEOUT, async {
        while let Some(result) = requests.join_next().await {
            if let Ok(Some((index, modalities))) = result {
                items[index].metadata["modalities"] = modalities;
            }
        }
    })
    .await;
}

pub(in crate::byok) fn parse_ollama_tags(val: &Value) -> Result<Vec<RawModelItem>, String> {
    let arr = val
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(|| "Ollama のモデル一覧形式を解釈できませんでした。".to_string())?;

    let mut items = Vec::with_capacity(arr.len());
    for entry in arr {
        let Some(id) = entry
            .get("model")
            .or_else(|| entry.get("name"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let name = entry
            .get("name")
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

pub(in crate::byok) fn ollama_modalities(details: &Value) -> Option<Value> {
    let capabilities = details.get("capabilities")?.as_array()?;
    let has = |name| {
        capabilities
            .iter()
            .any(|value| value.as_str() == Some(name))
    };
    let mut input = vec!["text"];
    if has("vision") {
        input.push("image");
    }
    if has("audio") {
        input.push("audio");
    }
    let output: Vec<_> = [
        ("completion", "text"),
        ("embedding", "embedding"),
        ("image", "image"),
        ("speech", "audio"),
    ]
    .into_iter()
    .filter_map(|(capability, mode)| has(capability).then_some(mode))
    .collect();
    Some(json!({"input": input, "output": output}))
}
