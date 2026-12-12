//! Ollama API (/api/chat), with the OpenAI-compatible /v1 endpoints as a fallback.

use reqwest::Client;
use reqwest::header::HeaderMap;
use serde_json::{Value, json};

use crate::byok::completion::PreparedTarget;
use crate::byok::http::{DISCOVERY_TIMEOUT, append_query_params, send_get_json, send_post_json};
use crate::byok::stream::{StreamAttempt, StreamFormat};
use crate::byok::types::CompleteResult;

use super::RawModelItem;
use super::openai::{build_openai_messages, extract_openai_text, parse_openai_models};

pub(super) async fn complete(
    target: &PreparedTarget,
    client: &Client,
    system_prompt: &str,
    user_prompt: &str,
    temperature: Option<f32>,
) -> Result<CompleteResult, String> {
    let ollama_root = target
        .base_url
        .strip_suffix("/v1")
        .unwrap_or(&target.base_url);
    let mut body = json!({
        "model": target.model,
        "stream": false,
        "messages": build_openai_messages(system_prompt, user_prompt),
    });
    if let Some(temp) = temperature {
        body["options"] = json!({ "temperature": temp });
    }

    let chat_url = format!("{ollama_root}/api/chat");
    match send_post_json(client, &chat_url, &target.headers, &target.query, &body).await {
        Ok(val) => {
            let text = val
                .pointer("/message/content")
                .and_then(Value::as_str)
                .ok_or_else(|| "Ollama の応答テキストが見つかりませんでした。".to_string())?
                .to_string();
            let model = val
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or(&target.model)
                .to_string();
            Ok(CompleteResult { text, model })
        }
        Err((Some(status), _)) if status == reqwest::StatusCode::NOT_FOUND => {
            let mut compat_body = json!({
                "model": target.model,
                "messages": build_openai_messages(system_prompt, user_prompt),
            });
            if let Some(temp) = temperature {
                compat_body["temperature"] = json!(temp);
            }
            let v1_url = format!("{ollama_root}/v1/chat/completions");
            let val = send_post_json(
                client,
                &v1_url,
                &target.headers,
                &target.query,
                &compat_body,
            )
            .await
            .map_err(|(_, msg)| msg)?;
            let text = extract_openai_text(&val)?;
            let model = val
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or(&target.model)
                .to_string();
            Ok(CompleteResult { text, model })
        }
        Err((_, msg)) => Err(msg),
    }
}

pub(super) fn stream_attempts(
    target: &PreparedTarget,
    system_prompt: &str,
    user_prompt: &str,
    temperature: Option<f32>,
) -> Vec<StreamAttempt> {
    let ollama_root = target
        .base_url
        .strip_suffix("/v1")
        .unwrap_or(&target.base_url);
    let mut body = json!({
        "model": target.model,
        "stream": true,
        "messages": build_openai_messages(system_prompt, user_prompt),
    });
    let mut compat_body = json!({
        "model": target.model,
        "stream": true,
        "messages": build_openai_messages(system_prompt, user_prompt),
    });
    if let Some(temp) = temperature {
        body["options"] = json!({ "temperature": temp });
        compat_body["temperature"] = json!(temp);
    }
    vec![
        StreamAttempt {
            url: format!("{ollama_root}/api/chat"),
            format: StreamFormat::Ollama,
            body,
            extra_query: Vec::new(),
        },
        StreamAttempt {
            url: format!("{ollama_root}/v1/chat/completions"),
            format: StreamFormat::OpenAi,
            body: compat_body,
            extra_query: Vec::new(),
        },
    ]
}

pub(super) async fn list_models(
    client: &Client,
    base_url: &str,
    headers: &HeaderMap,
    query: &[(String, String)],
) -> Result<Vec<RawModelItem>, String> {
    Ok({
        let ollama_root = base_url.strip_suffix("/v1").unwrap_or(base_url);
        let tags_url = format!("{ollama_root}/api/tags");
        match send_get_json(client, &tags_url, headers, query).await {
            Ok(val) => {
                let mut items = parse_ollama_tags(&val)?;
                get_ollama_model_details(&mut items, client, ollama_root, headers, query).await;
                items
            }
            Err((Some(_), _)) => {
                let v1_url = format!("{ollama_root}/v1/models");
                let val = send_get_json(client, &v1_url, headers, query)
                    .await
                    .map_err(|(_, msg)| msg)?;
                parse_openai_models(&val)?
            }
            Err((None, msg)) => return Err(msg),
        }
    })
}

pub(in crate::byok) async fn get_ollama_model_details(
    items: &mut [RawModelItem],
    client: &Client,
    root: &str,
    headers: &HeaderMap,
    query: &[(String, String)],
) {
    let url = append_query_params(&format!("{root}/api/show"), query);
    let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
    let mut requests = tokio::task::JoinSet::new();
    for (index, item) in items.iter().enumerate() {
        let request = client
            .post(&url)
            .headers(headers.clone())
            .json(&json!({"model": item.id}));
        let permits = permits.clone();
        requests.spawn(async move {
            let _permit = permits.acquire().await.ok()?;
            let details = request
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?
                .json()
                .await
                .ok()?;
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
