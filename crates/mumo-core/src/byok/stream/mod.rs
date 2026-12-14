mod sse;

use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::Client;
use reqwest::header::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::byok::completion::{PreparedTarget, refuses_temperature};
use crate::byok::http::{append_query_params, http_error_message_for_auth, map_reqwest_error};
use crate::byok::providers;
use crate::byok::types::{CompleteResult, EMPTY_RESPONSE, ProviderKind};

pub(in crate::byok) use sse::StreamFormat;
use sse::{LineSplitter, StreamItem, parse_stream_line};

pub(in crate::byok) struct StreamAttempt {
    pub(in crate::byok) url: String,
    pub(in crate::byok) format: StreamFormat,
    pub(in crate::byok) body: Value,
    pub(in crate::byok) extra_query: Vec<(String, String)>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentInput {
    name: String,
    mime_type: String,
    data: String,
}

impl std::fmt::Debug for AttachmentInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttachmentInput")
            .field("mime_type", &self.mime_type)
            .finish_non_exhaustive()
    }
}

impl AttachmentInput {
    pub(crate) fn is_pdf(&self) -> bool {
        self.mime_type == "application/pdf"
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        const MAX_BYTES: usize = 10 * 1024 * 1024;
        let invalid = || "添付ファイルの形式を確認してください。".to_string();
        if self.data.len() > MAX_BYTES.div_ceil(3) * 4 {
            return Err("10 MB 以下のファイルを選択してください。".into());
        }
        let bytes = STANDARD.decode(&self.data).map_err(|_| invalid())?;
        if bytes.len() > MAX_BYTES {
            return Err("10 MB 以下のファイルを選択してください。".into());
        }
        let matches_type = match self.mime_type.as_str() {
            "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "image/jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
            "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
            "image/gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
            "application/pdf" => bytes.starts_with(b"%PDF-"),
            _ => false,
        };
        if !matches_type {
            return Err(invalid());
        }
        Ok(())
    }

    fn add_to(&self, attempt: &mut StreamAttempt, user_prompt: &str) {
        let body = &mut attempt.body;
        match attempt.format {
            StreamFormat::OpenAi => {
                let user = body["messages"].as_array_mut().unwrap().last_mut().unwrap();
                let url = format!("data:{};base64,{}", self.mime_type, self.data);
                let part = if self.is_pdf() {
                    json!({"type": "file", "file": {"filename": self.name, "file_data": url}})
                } else {
                    json!({"type": "image_url", "image_url": {"url": url}})
                };
                user["content"] = json!([{"type": "text", "text": user_prompt}, part]);
            }
            StreamFormat::OpenAiResponses => {
                let user = body["input"].as_array_mut().unwrap().last_mut().unwrap();
                let url = format!("data:{};base64,{}", self.mime_type, self.data);
                let part = if self.is_pdf() {
                    json!({"type": "input_file", "filename": self.name, "file_data": url})
                } else {
                    json!({"type": "input_image", "image_url": url})
                };
                user["content"] = json!([{"type": "input_text", "text": user_prompt}, part]);
            }
            StreamFormat::Ollama => {
                let user = body["messages"].as_array_mut().unwrap().last_mut().unwrap();
                user["images"] = json!([self.data]);
            }
            StreamFormat::Anthropic => {
                body["messages"][0]["content"] = json!([
                    {"type": "text", "text": user_prompt},
                    {"type": if self.is_pdf() { "document" } else { "image" }, "source": {
                        "type": "base64", "media_type": self.mime_type, "data": self.data
                    }}
                ]);
            }
            StreamFormat::Gemini => {
                body["contents"][0]["parts"] = json!([
                    {"text": user_prompt},
                    {"inlineData": {"mimeType": self.mime_type, "data": self.data}}
                ]);
            }
        }
    }
}

struct StreamPrompt<'a> {
    system: &'a str,
    user: &'a str,
    attachment: Option<&'a AttachmentInput>,
}

async fn send_post_stream(
    client: &Client,
    url: &str,
    headers: &HeaderMap,
    query: &[(String, String)],
    body: &Value,
    auth_mode: crate::byok::types::AuthMode,
) -> Result<reqwest::Response, (Option<reqwest::StatusCode>, String)> {
    let full_url = append_query_params(url, query);
    let resp = client
        .post(&full_url)
        .headers(headers.clone())
        .json(body)
        .send()
        .await
        .map_err(|e| (None, map_reqwest_error(&e)))?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err((
            Some(status),
            http_error_message_for_auth(status, &body, Some(auth_mode)),
        ));
    }
    Ok(resp)
}

impl PreparedTarget {
    /// The requests to try, in order: the first, then a fallback for servers whose base URL lacks the `/v1` segment.
    fn stream_attempts(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        temperature: Option<f32>,
    ) -> Vec<StreamAttempt> {
        providers::stream_attempts(self, system_prompt, user_prompt, temperature)
    }

    /// Like `complete`, but hands each piece of text to `on_delta` as it arrives. Returns the whole text.
    pub(crate) async fn stream(
        &self,
        client: &Client,
        system_prompt: &str,
        user_prompt: &str,
        temperature: Option<f32>,
        on_delta: &mut (dyn FnMut(&str) + Send),
    ) -> Result<CompleteResult, String> {
        self.stream_prompt(
            client,
            StreamPrompt {
                system: system_prompt,
                user: user_prompt,
                attachment: None,
            },
            temperature,
            on_delta,
        )
        .await
    }

    pub(crate) async fn stream_with_attachment(
        &self,
        client: &Client,
        system_prompt: &str,
        user_prompt: &str,
        attachment: &AttachmentInput,
        temperature: Option<f32>,
        on_delta: &mut (dyn FnMut(&str) + Send),
    ) -> Result<CompleteResult, String> {
        if self.translation_only || self.kind == ProviderKind::ManagedLocal {
            return Err("このモデルは添付ファイルに対応していません。".into());
        }
        if attachment.is_pdf()
            && !matches!(
                self.kind,
                ProviderKind::Gemini
                    | ProviderKind::Anthropic
                    | ProviderKind::AnthropicCompat
                    | ProviderKind::Openai
                    | ProviderKind::OpenaiCompat
            )
        {
            return Err("このプロバイダーは PDF の添付に対応していません。".into());
        }
        self.stream_prompt(
            client,
            StreamPrompt {
                system: system_prompt,
                user: user_prompt,
                attachment: Some(attachment),
            },
            temperature,
            on_delta,
        )
        .await
    }

    async fn stream_prompt(
        &self,
        client: &Client,
        prompt: StreamPrompt<'_>,
        temperature: Option<f32>,
        on_delta: &mut (dyn FnMut(&str) + Send),
    ) -> Result<CompleteResult, String> {
        let client = self
            .local_server
            .as_ref()
            .map_or(client, |server| &server.client);
        let temperature = self.effective_temperature(temperature);
        // A refusal comes back with the status, before any text, so nothing has reached `on_delta` when it is retried.
        match self
            .stream_once(client, &prompt, temperature, &mut *on_delta)
            .await
        {
            Err(message) if temperature.is_some() && refuses_temperature(&message) => {
                self.remember_temperature_refused();
                self.stream_once(client, &prompt, None, on_delta).await
            }
            result => result,
        }
    }

    /// Sends the attempts in order until one is accepted. A missing endpoint (404) moves on to the next attempt, unless
    /// it was the last; any other failure ends it.
    async fn open_stream(
        &self,
        client: &Client,
        attempts: &[StreamAttempt],
    ) -> Result<(reqwest::Response, StreamFormat), String> {
        let last = attempts.len() - 1;
        let mut opened = None;
        for (i, attempt) in attempts.iter().enumerate() {
            let mut query = self.query.clone();
            query.extend(attempt.extra_query.iter().cloned());
            match send_post_stream(
                client,
                &attempt.url,
                &self.headers,
                &query,
                &attempt.body,
                self.auth_mode,
            )
            .await
            {
                Ok(resp) => {
                    opened = Some((resp, attempt.format));
                    break;
                }
                Err((Some(status), _)) if status == reqwest::StatusCode::NOT_FOUND && i < last => {}
                Err((_, message)) => return Err(message),
            }
        }
        opened.ok_or_else(|| "応答を開始できませんでした。".to_string())
    }

    async fn stream_once(
        &self,
        client: &Client,
        prompt: &StreamPrompt<'_>,
        temperature: Option<f32>,
        on_delta: &mut (dyn FnMut(&str) + Send),
    ) -> Result<CompleteResult, String> {
        let mut attempts = self.stream_attempts(prompt.system, prompt.user, temperature);
        if let Some(attachment) = prompt.attachment {
            for attempt in &mut attempts {
                attachment.add_to(attempt, prompt.user);
            }
        }
        let (resp, format) = self.open_stream(client, &attempts).await?;
        let text = read_stream(resp, format, on_delta).await?;
        Ok(CompleteResult {
            text,
            model: self.model.clone(),
        })
    }
}

/// Reads the stream to its end, handing each piece of text to `on_delta`, and returns the whole text.
async fn read_stream(
    mut resp: reqwest::Response,
    format: StreamFormat,
    on_delta: &mut (dyn FnMut(&str) + Send),
) -> Result<String, String> {
    let mut splitter = LineSplitter::default();
    let mut text = String::new();
    let mut finished = false;
    while !finished {
        let Some(chunk) = resp.chunk().await.map_err(|e| map_reqwest_error(&e))? else {
            break;
        };
        for line in splitter.push(&chunk) {
            finished = apply_stream_item(parse_stream_line(format, &line), &mut text, on_delta)?;
            if finished {
                break;
            }
        }
    }
    if !finished
        && let Some(line) = splitter.finish()
    {
        finished = apply_stream_item(parse_stream_line(format, &line), &mut text, on_delta)?;
    }
    // OpenAI Responses API (SIWC) must only be treated as successful after an explicit
    // `response.completed` terminal event; an interrupted stream must error instead of
    // returning partial text as a completed translation.
    if format == StreamFormat::OpenAiResponses && !finished {
        return Err(
            "MUMO_STREAM_INTERRUPTED:応答ストリームが完了イベントを受け取る前に中断されました。"
                .to_string(),
        );
    }
    if text.trim().is_empty() {
        return Err(EMPTY_RESPONSE.to_string());
    }
    Ok(text)
}

/// Returns whether the stream said it is over.
fn apply_stream_item(
    item: StreamItem,
    text: &mut String,
    on_delta: &mut (dyn FnMut(&str) + Send),
) -> Result<bool, String> {
    match item {
        StreamItem::Text(piece) => {
            text.push_str(&piece);
            on_delta(&piece);
            Ok(false)
        }
        StreamItem::Done => Ok(true),
        StreamItem::Error(message) => Err(message),
        StreamItem::Skip => Ok(false),
    }
}

#[cfg(test)]
mod tests;
