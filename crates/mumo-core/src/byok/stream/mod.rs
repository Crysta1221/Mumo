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
mod tests {
    use crate::byok::types::ProviderKind;
    use std::time::Duration;

    use super::*;

    #[test]
    fn parses_openai_stream_lines() {
        let f = StreamFormat::OpenAi;
        assert_eq!(
            parse_stream_line(f, r#"data: {"choices":[{"delta":{"content":"こん"}}]}"#),
            StreamItem::Text("こん".to_string())
        );
        // The first chunk carries only the role; the last one only a finish reason.
        assert_eq!(
            parse_stream_line(f, r#"data: {"choices":[{"delta":{"role":"assistant"}}]}"#),
            StreamItem::Skip
        );
        assert_eq!(
            parse_stream_line(
                f,
                r#"data: {"choices":[{"delta":{},"finish_reason":"stop"}]}"#
            ),
            StreamItem::Skip
        );
        assert_eq!(parse_stream_line(f, "data: [DONE]"), StreamItem::Done);
        assert_eq!(parse_stream_line(f, ": keep-alive"), StreamItem::Skip);
        assert_eq!(
            parse_stream_line(f, r#"data: {"error":{"message":"quota"}}"#),
            StreamItem::Error("quota".to_string())
        );
    }

    #[test]
    fn parses_anthropic_stream_lines() {
        let f = StreamFormat::Anthropic;
        assert_eq!(
            parse_stream_line(f, "event: content_block_delta"),
            StreamItem::Skip
        );
        assert_eq!(
            parse_stream_line(
                f,
                r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hello"}}"#
            ),
            StreamItem::Text("Hello".to_string())
        );
        // Extended thinking arrives as another delta type and is not part of the answer.
        assert_eq!(
            parse_stream_line(
                f,
                r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}"#
            ),
            StreamItem::Skip
        );
        assert_eq!(
            parse_stream_line(f, r#"data: {"type":"message_stop"}"#),
            StreamItem::Done
        );
        assert_eq!(
            parse_stream_line(
                f,
                r#"data: {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#
            ),
            StreamItem::Error("Overloaded".to_string())
        );
    }

    #[test]
    fn parses_gemini_and_ollama_stream_lines() {
        assert_eq!(
            parse_stream_line(
                StreamFormat::Gemini,
                r#"data: {"candidates":[{"content":{"parts":[{"text":"Hi"},{"text":"!"}]}}]}"#
            ),
            StreamItem::Text("Hi!".to_string())
        );
        assert_eq!(
            parse_stream_line(
                StreamFormat::Gemini,
                r#"data: {"candidates":[{"content":{"parts":[{"text":"plan","thought":true}]}}]}"#
            ),
            StreamItem::Skip
        );
        assert_eq!(
            parse_stream_line(
                StreamFormat::Ollama,
                r#"{"message":{"role":"assistant","content":"はい"},"done":false}"#
            ),
            StreamItem::Text("はい".to_string())
        );
        assert_eq!(
            parse_stream_line(
                StreamFormat::Ollama,
                r#"{"message":{"role":"assistant","content":""},"done":true}"#
            ),
            StreamItem::Done
        );
    }

    #[tokio::test]
    async fn reports_a_gemini_stream_without_answer_text() {
        use crate::test_http::{Response, serve};

        let body = concat!(
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"plan\",\"thought\":true}]}}]}\n\n",
            "data: {\"candidates\":[{\"finishReason\":\"STOP\"}]}\n\n",
        );
        let (url, server) = serve(vec![Response {
            status: "200 OK",
            content_type: "text/event-stream",
            extra_headers: String::new(),
            body: body.as_bytes().to_vec(),
        }])
        .await;
        let response = Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(url)
            .send()
            .await
            .unwrap();
        let error = read_stream(response, StreamFormat::Gemini, &mut |_| {
            panic!("thoughts must not be emitted as answer text");
        })
        .await
        .unwrap_err();
        assert_eq!(error, EMPTY_RESPONSE);
        server.await.unwrap();
    }

    #[test]
    fn splits_lines_across_chunks_and_multibyte_boundaries() {
        let mut splitter = LineSplitter::default();
        let bytes = "data: あ\r\ndata: い\n".as_bytes();
        // Cut inside the three bytes of "あ".
        let (first, second) = bytes.split_at(8);
        assert!(splitter.push(first).is_empty());
        assert_eq!(
            splitter.push(second),
            vec!["data: あ".to_string(), "data: い".to_string()]
        );
        assert_eq!(splitter.finish(), None);
        assert!(splitter.push(b"tail").is_empty());
        assert_eq!(splitter.finish(), Some("tail".to_string()));
    }

    /// Reads one request (headers and body) and returns its path and body.
    fn read_request(conn: &mut std::net::TcpStream) -> (String, String) {
        use std::io::Read;
        let mut data = Vec::new();
        let mut buf = [0u8; 1024];
        loop {
            let n = conn.read(&mut buf).unwrap();
            data.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&data).to_string();
            if let Some(end) = text.find("\r\n\r\n") {
                let length = text
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                if data.len() >= end + 4 + length {
                    let path = text
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or_default()
                        .to_string();
                    return (path, text[end + 4..].to_string());
                }
            }
            assert!(n > 0, "connection closed before the request was complete");
        }
    }

    /// Serves OpenAI-style streams on `/v1/chat/completions` in two chunks that cut a character in half, and answers
    /// every other path with 404.
    fn serve_stream(
        listener: std::net::TcpListener,
        connections: usize,
    ) -> std::thread::JoinHandle<()> {
        use std::io::Write;
        std::thread::spawn(move || {
            for _ in 0..connections {
                let (mut conn, _) = listener.accept().unwrap();
                let (path, _) = read_request(&mut conn);
                if path != "/v1/chat/completions" {
                    conn.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .unwrap();
                    continue;
                }
                conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n").unwrap();
                let body = "data: {\"choices\":[{\"delta\":{\"content\":\"こんにちは\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"、世界\"}}]}\n\ndata: [DONE]\n\n".as_bytes();
                // Cut inside the first character.
                for part in [&body[..40], &body[40..]] {
                    write!(conn, "{:x}\r\n", part.len()).unwrap();
                    conn.write_all(part).unwrap();
                    conn.write_all(b"\r\n").unwrap();
                    conn.flush().unwrap();
                    std::thread::sleep(Duration::from_millis(30));
                }
                conn.write_all(b"0\r\n\r\n").unwrap();
            }
        })
    }

    fn test_target(base_url: String) -> PreparedTarget {
        PreparedTarget {
            local_server: None,
            local_profile: None,
            provider_id: "fixture".to_string(),
            model: "m".to_string(),
            translation_only: false,
            kind: ProviderKind::OpenaiCompat,
            auth_mode: crate::byok::types::AuthMode::Default,
            base_url,
            headers: HeaderMap::new(),
            query: Vec::new(),
        }
    }

    #[test]
    fn puts_the_image_in_each_provider_request_including_fallbacks() {
        let image = AttachmentInput {
            name: "image.png".into(),
            mime_type: "image/png".into(),
            data: "original".into(),
        };
        let mut target = test_target("http://localhost:9".into());
        for kind in [
            ProviderKind::OpenaiCompat,
            ProviderKind::Ollama,
            ProviderKind::AnthropicCompat,
            ProviderKind::Gemini,
        ] {
            target.kind = kind;
            for mut attempt in target.stream_attempts("system", "translate", None) {
                image.add_to(&mut attempt, "translate");
                let body = attempt.body;
                match attempt.format {
                    StreamFormat::OpenAi => assert_eq!(
                        body["messages"][1]["content"],
                        json!([
                            {"type": "text", "text": "translate"},
                            {"type": "image_url", "image_url": {"url": "data:image/png;base64,original"}}
                        ])
                    ),
                    StreamFormat::Ollama => {
                        assert_eq!(body["messages"][1]["content"], "translate");
                        assert_eq!(body["messages"][1]["images"], json!(["original"]));
                    }
                    StreamFormat::Anthropic => assert_eq!(
                        body["messages"][0]["content"][1]["source"],
                        json!({"type": "base64", "media_type": "image/png", "data": "original"})
                    ),
                    StreamFormat::Gemini => assert_eq!(
                        body["contents"][0]["parts"][1]["inlineData"],
                        json!({"mimeType": "image/png", "data": "original"})
                    ),
                    StreamFormat::OpenAiResponses => assert_eq!(
                        body["input"][0]["content"][1]["image_url"],
                        json!("data:image/png;base64,original")
                    ),
                }
            }
        }
    }

    #[test]
    fn encodes_pdfs_with_each_supported_provider_protocol() {
        let file = AttachmentInput {
            name: "notes.pdf".into(),
            mime_type: "application/pdf".into(),
            data: "JVBERi0xLjcK".into(),
        };
        file.validate().unwrap();
        let mut target = test_target("http://localhost:9".into());
        for kind in [
            ProviderKind::OpenaiCompat,
            ProviderKind::AnthropicCompat,
            ProviderKind::Gemini,
        ] {
            target.kind = kind;
            for mut attempt in target.stream_attempts("system", "user", None) {
                file.add_to(&mut attempt, "user");
                match attempt.format {
                    StreamFormat::OpenAi => assert_eq!(
                        attempt.body["messages"][1]["content"][1],
                        json!({"type": "file", "file": {"filename": "notes.pdf", "file_data": "data:application/pdf;base64,JVBERi0xLjcK"}}),
                    ),
                    StreamFormat::Anthropic => assert_eq!(
                        attempt.body["messages"][0]["content"][1],
                        json!({"type": "document", "source": {"type": "base64", "media_type": "application/pdf", "data": file.data}}),
                    ),
                    StreamFormat::Gemini => assert_eq!(
                        attempt.body["contents"][0]["parts"][1]["inlineData"],
                        json!({"mimeType": "application/pdf", "data": file.data}),
                    ),
                    StreamFormat::OpenAiResponses => assert_eq!(
                        attempt.body["input"][0]["content"][1]["file_data"],
                        json!("data:application/pdf;base64,JVBERi0xLjcK"),
                    ),
                    StreamFormat::Ollama => unreachable!(),
                }
            }
        }
    }

    #[tokio::test]
    async fn streams_pieces_as_they_arrive_over_http() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = serve_stream(listener, 1);
        let client = Client::builder().no_proxy().build().unwrap();
        let target = test_target(format!("http://127.0.0.1:{port}/v1"));

        let mut pieces = Vec::new();
        let result = target
            .stream(&client, "system", "user", Some(0.1), &mut |piece| {
                pieces.push(piece.to_string())
            })
            .await
            .unwrap();
        server.join().unwrap();

        assert_eq!(result.text, "こんにちは、世界");
        assert_eq!(pieces.concat(), "こんにちは、世界");
        // The first chunk ended inside "こ": no piece is garbled and the pieces really did arrive apart.
        assert!(pieces.len() >= 2, "{pieces:?}");
    }

    #[tokio::test]
    async fn falls_back_to_the_v1_path_when_the_first_is_missing() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // The base URL has no `/v1`: the first request is to `/chat/completions` (404), the second to `/v1/...`.
        let server = serve_stream(listener, 2);
        let client = Client::builder().no_proxy().build().unwrap();
        let target = test_target(format!("http://127.0.0.1:{port}"));

        let result = target
            .stream(&client, "system", "user", None, &mut |_| {})
            .await
            .unwrap();
        server.join().unwrap();
        assert_eq!(result.text, "こんにちは、世界");
    }

    #[tokio::test]
    async fn retries_without_temperature_when_the_model_refuses_it() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let mut bodies = Vec::new();
            for _ in 0..3 {
                let (mut conn, _) = listener.accept().unwrap();
                let (_, body) = read_request(&mut conn);
                let (status, reply) = if body.contains("\"temperature\"") {
                    (
                        "400 Bad Request",
                        r#"{"error":{"message":"Unsupported parameter: 'temperature' is not supported with this model."}}"#,
                    )
                } else {
                    (
                        "200 OK",
                        r#"{"model":"m","choices":[{"message":{"content":"ok"}}]}"#,
                    )
                };
                write!(
                    conn,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
                bodies.push(body);
            }
            bodies
        });
        let client = Client::builder().no_proxy().build().unwrap();
        let mut target = test_target(format!("http://127.0.0.1:{port}/v1"));
        target.kind = ProviderKind::Openai;

        let first = target.complete(&client, "s", "u", Some(0.2)).await.unwrap();
        let second = target.complete(&client, "s", "u", Some(0.2)).await.unwrap();
        let bodies = server.join().unwrap();

        assert_eq!(first.text, "ok");
        assert_eq!(second.text, "ok");
        assert!(bodies[0].contains("temperature"), "the first try sends it");
        assert!(!bodies[1].contains("temperature"), "the retry does not");
        assert!(
            !bodies[2].contains("temperature"),
            "a model that refused is not asked again"
        );
    }

    #[test]
    fn anthropic_is_never_sent_a_temperature() {
        let mut target = test_target("https://api.anthropic.com/v1".to_string());
        target.kind = ProviderKind::Anthropic;
        assert_eq!(target.effective_temperature(Some(0.2)), None);
        // A gateway speaking Anthropic's protocol keeps it, on the older API version that still accepts it.
        target.kind = ProviderKind::AnthropicCompat;
        assert_eq!(target.effective_temperature(Some(0.2)), Some(0.2));

        // ChatGPT OAuth (SIWC Responses API preview) also drops temperature.
        target.kind = ProviderKind::Openai;
        target.auth_mode = crate::byok::types::AuthMode::OAuth;
        assert_eq!(target.effective_temperature(Some(0.2)), None);
    }

    #[tokio::test]
    async fn responses_stream_requires_explicit_response_completed_event() {
        use crate::byok::types::ByokErrorKind;
        use crate::test_http::{Response, serve};

        // 1. Truncated stream with text delta but NO `response.completed` must error.
        let truncated_body = concat!(
            "event: response.output_text.delta\n",
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"途中まで\"}\n\n",
        );
        // 2. Stream ending with `[DONE]` but NO `response.completed` must also error.
        let done_only_body = concat!(
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"途中まで\"}\n\n",
            "data: [DONE]\n\n",
        );
        // 3. Stream with `response.failed` and SIWC usage-limit error surfaces structured error.
        let limit_body = concat!(
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"一部\"}\n\n",
            "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"subscription_sharing_usage_limit_exceeded\",\"message\":\"limit\"}}}\n\n",
        );
        // 4. Stream ending with `response.completed` succeeds.
        let complete_body = concat!(
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"こんにちは\"}\n\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\"}}\n\n",
        );

        let (url, server) = serve(
            [truncated_body, done_only_body, limit_body, complete_body]
                .into_iter()
                .map(|b| Response {
                    status: "200 OK",
                    content_type: "text/event-stream",
                    extra_headers: String::new(),
                    body: b.as_bytes().to_vec(),
                })
                .collect(),
        )
        .await;
        let client = Client::builder().no_proxy().build().unwrap();

        let err1 = read_stream(
            client.get(&url).send().await.unwrap(),
            StreamFormat::OpenAiResponses,
            &mut |_| {},
        )
        .await
        .unwrap_err();
        assert_eq!(ByokErrorKind::classify(&err1), ByokErrorKind::StreamInterrupted);

        let err2 = read_stream(
            client.get(&url).send().await.unwrap(),
            StreamFormat::OpenAiResponses,
            &mut |_| {},
        )
        .await
        .unwrap_err();
        assert_eq!(ByokErrorKind::classify(&err2), ByokErrorKind::StreamInterrupted);

        let err3 = read_stream(
            client.get(&url).send().await.unwrap(),
            StreamFormat::OpenAiResponses,
            &mut |_| {},
        )
        .await
        .unwrap_err();
        assert_eq!(
            ByokErrorKind::classify(&err3),
            ByokErrorKind::ChatGptUsageLimitReached
        );

        let ok = read_stream(
            client.get(&url).send().await.unwrap(),
            StreamFormat::OpenAiResponses,
            &mut |_| {},
        )
        .await
        .unwrap();
        assert_eq!(ok, "こんにちは");

        server.await.unwrap();
    }
}
