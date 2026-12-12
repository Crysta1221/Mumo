//! OpenAI-style Chat Completions: OpenAI, Groq, xAI and OpenAI-compatible gateways.

use reqwest::Client;
use reqwest::header::HeaderMap;
use serde_json::{Value, json};

use crate::byok::completion::PreparedTarget;
use crate::byok::http::{send_get_json, send_post_json};
use crate::byok::managed_local::Profile;
use crate::byok::stream::{StreamAttempt, StreamFormat};
use crate::byok::types::{CompleteResult, ProviderKind};

use super::RawModelItem;

fn apply_local_profile_options(target: &PreparedTarget, body: &mut Value) {
    if matches!(target.local_profile, Some(Profile::Plamo)) {
        body["stop"] = json!(["<|plamo:tag|>", "<|plamo:bos|>"]);
    }
    if matches!(target.local_profile, Some(Profile::Index)) {
        body["chat_template_kwargs"] = json!({ "enable_thinking": false });
    }
}

pub(super) async fn complete(
    target: &PreparedTarget,
    client: &Client,
    system_prompt: &str,
    user_prompt: &str,
    temperature: Option<f32>,
) -> Result<CompleteResult, String> {
    let mut body = json!({
        "model": target.model,
        "messages": build_openai_messages(system_prompt, user_prompt),
    });
    apply_local_profile_options(target, &mut body);
    if let Some(temp) = temperature {
        body["temperature"] = json!(temp);
    }

    let url = format!("{}/chat/completions", target.base_url);
    let val = match send_post_json(client, &url, &target.headers, &target.query, &body).await {
        Ok(v) => v,
        Err((Some(status), _))
            if target.kind == ProviderKind::OpenaiCompat
                && status == reqwest::StatusCode::NOT_FOUND
                && !target.base_url.ends_with("/v1") =>
        {
            let fallback = format!("{}/v1/chat/completions", target.base_url);
            send_post_json(client, &fallback, &target.headers, &target.query, &body)
                .await
                .map_err(|(_, msg)| msg)?
        }
        Err((_, msg)) => return Err(msg),
    };
    let text = extract_openai_text(&val)?;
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
        "messages": build_openai_messages(system_prompt, user_prompt),
        "stream": true,
    });
    apply_local_profile_options(target, &mut body);
    if let Some(temp) = temperature {
        body["temperature"] = json!(temp);
    }
    let mut attempts = vec![StreamAttempt {
        url: format!("{}/chat/completions", target.base_url),
        format: StreamFormat::OpenAi,
        body: body.clone(),
        extra_query: Vec::new(),
    }];
    if target.kind == ProviderKind::OpenaiCompat && !target.base_url.ends_with("/v1") {
        attempts.push(StreamAttempt {
            url: format!("{}/v1/chat/completions", target.base_url),
            format: StreamFormat::OpenAi,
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
        ProviderKind::OpenaiCompat => {
            let url = format!("{base_url}/models");
            let val = match send_get_json(client, &url, headers, query).await {
                Ok(v) => v,
                Err((Some(status), _))
                    if status == reqwest::StatusCode::NOT_FOUND && !base_url.ends_with("/v1") =>
                {
                    let fallback_url = format!("{base_url}/v1/models");
                    send_get_json(client, &fallback_url, headers, query)
                        .await
                        .map_err(|(_, msg)| msg)?
                }
                Err((_, msg)) => return Err(msg),
            };
            parse_openai_models(&val)?
        }
        _ => {
            let url = format!("{base_url}/models");
            let val = send_get_json(client, &url, headers, query)
                .await
                .map_err(|(_, msg)| msg)?;
            parse_openai_models(&val)?
        }
    })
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

pub(in crate::byok) fn build_openai_messages(system_prompt: &str, user_prompt: &str) -> Vec<Value> {
    let mut messages = Vec::new();
    if !system_prompt.trim().is_empty() {
        messages.push(json!({ "role": "system", "content": system_prompt }));
    }
    messages.push(json!({ "role": "user", "content": user_prompt }));
    messages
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
        let Some(id) = entry.get("id").and_then(Value::as_str) else {
            continue;
        };
        let name = entry
            .get("name")
            .or_else(|| entry.get("display_name"))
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
mod tests {
    use super::*;

    fn target_with_profile(local_profile: Option<Profile>) -> PreparedTarget {
        PreparedTarget {
            provider_id: "mumo-local".into(),
            model: "test-model".into(),
            translation_only: local_profile.is_some_and(Profile::translation_only),
            kind: ProviderKind::ManagedLocal,
            base_url: "http://127.0.0.1:0/v1".into(),
            headers: HeaderMap::new(),
            query: Vec::new(),
            local_server: None,
            local_profile,
        }
    }

    #[test]
    fn apply_local_profile_options_sets_stop_and_thinking_flags() {
        let mut plamo_body = json!({});
        apply_local_profile_options(&target_with_profile(Some(Profile::Plamo)), &mut plamo_body);
        assert_eq!(
            plamo_body["stop"],
            json!(["<|plamo:tag|>", "<|plamo:bos|>"])
        );
        assert!(plamo_body.get("chat_template_kwargs").is_none());

        let mut index_body = json!({});
        apply_local_profile_options(&target_with_profile(Some(Profile::Index)), &mut index_body);
        assert_eq!(
            index_body["chat_template_kwargs"],
            json!({ "enable_thinking": false })
        );
        assert!(index_body.get("stop").is_none());

        let mut chat_body = json!({});
        apply_local_profile_options(&target_with_profile(Some(Profile::Chat)), &mut chat_body);
        assert_eq!(chat_body, json!({}));

        let mut none_body = json!({});
        apply_local_profile_options(&target_with_profile(None), &mut none_body);
        assert_eq!(none_body, json!({}));
    }
}
