//! Gemini API (generateContent / streamGenerateContent).

use reqwest::Client;
use reqwest::header::HeaderMap;
use serde_json::{Value, json};

use crate::byok::completion::PreparedTarget;
use crate::byok::http::{send_get_json, send_post_json};
use crate::byok::stream::{StreamAttempt, StreamFormat};
use crate::byok::types::CompleteResult;

use super::RawModelItem;

pub(super) async fn complete(
    target: &PreparedTarget,
    client: &Client,
    system_prompt: &str,
    user_prompt: &str,
    temperature: Option<f32>,
) -> Result<CompleteResult, String> {
    let mut body = json!({
        "contents": [{ "role": "user", "parts": [{ "text": user_prompt }] }],
    });
    if !system_prompt.trim().is_empty() {
        body["systemInstruction"] = json!({
            "parts": [{ "text": system_prompt }]
        });
    }
    if let Some(temp) = temperature {
        body["generationConfig"] = json!({ "temperature": temp });
    }

    let model_name = target
        .model
        .strip_prefix("models/")
        .unwrap_or(&target.model);
    let url = format!("{}/models/{model_name}:generateContent", target.base_url);
    let val = send_post_json(client, &url, &target.headers, &target.query, &body)
        .await
        .map_err(|(_, msg)| msg)?;
    let text = val
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("")
        })
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Gemini の応答テキストが見つかりませんでした。".to_string())?;
    Ok(CompleteResult {
        text,
        model: model_name.to_string(),
    })
}

pub(super) fn stream_attempts(
    target: &PreparedTarget,
    system_prompt: &str,
    user_prompt: &str,
    temperature: Option<f32>,
) -> Vec<StreamAttempt> {
    let mut body = json!({
        "contents": [{ "role": "user", "parts": [{ "text": user_prompt }] }],
    });
    if !system_prompt.trim().is_empty() {
        body["systemInstruction"] = json!({ "parts": [{ "text": system_prompt }] });
    }
    if let Some(temp) = temperature {
        body["generationConfig"] = json!({ "temperature": temp });
    }
    let model_name = target
        .model
        .strip_prefix("models/")
        .unwrap_or(&target.model);
    vec![StreamAttempt {
        url: format!(
            "{}/models/{model_name}:streamGenerateContent",
            target.base_url
        ),
        format: StreamFormat::Gemini,
        body,
        extra_query: vec![("alt".to_string(), "sse".to_string())],
    }]
}

pub(super) async fn list_models(
    client: &Client,
    base_url: &str,
    headers: &HeaderMap,
    query: &[(String, String)],
) -> Result<Vec<RawModelItem>, String> {
    let url = format!("{base_url}/models");
    let mut params = query.to_vec();
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::new();
    loop {
        let val = send_get_json(client, &url, headers, &params)
            .await
            .map_err(|(_, msg)| msg)?;
        items.extend(parse_gemini_models(&val)?);
        let Some(token) = val["nextPageToken"].as_str().filter(|t| !t.is_empty()) else {
            return Ok(items);
        };
        if !seen.insert(token.to_owned()) || seen.len() > 100 {
            return Err("Invalid Gemini model pagination".into());
        }
        params.truncate(query.len());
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
        let id = raw_name.strip_prefix("models/").unwrap_or(raw_name);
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
mod tests {
    use super::*;

    #[tokio::test]
    async fn finds_tts_on_later_pages_and_preserves_query() {
        use crate::test_http::{Response, serve};

        let (base, server) = serve(vec![
            Response::json("200 OK", json!({
                "models": [{"name": "models/chat"}], "nextPageToken": "second"
            })),
            Response::json("200 OK", json!({
                "models": [{"name": "models/gemini-test-tts"}]
            })),
        ])
        .await;
        let models = list_models(
            &Client::new(),
            &base,
            &HeaderMap::new(),
            &[("key".into(), "test".into())],
        )
        .await
        .unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[1].id, "gemini-test-tts");
        let requests = server.await.unwrap();
        assert!(requests[1].head.contains("key=test&pageToken=second"));
    }

    #[test]
    fn parses_gemini_models_and_strips_prefix() {
        let val = json!({
            "models": [
                {
                    "name": "models/gemini-2.5-flash",
                    "displayName": "Gemini 2.5 Flash",
                    "inputTokenLimit": 1048576,
                    "supportedGenerationMethods": ["generateContent", "countTokens"]
                },
                {
                    "name": "models/text-embedding-004",
                    "supportedGenerationMethods": ["embedContent"]
                }
            ]
        });
        let parsed = parse_gemini_models(&val).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].id, "gemini-2.5-flash");
        assert_eq!(parsed[0].name.as_deref(), Some("Gemini 2.5 Flash"));
        assert_eq!(
            parsed[1].metadata["supportedGenerationMethods"][0],
            "embedContent"
        );
    }
}
