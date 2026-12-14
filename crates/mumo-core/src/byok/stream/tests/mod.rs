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
    assert_eq!(
        ByokErrorKind::classify(&err1),
        ByokErrorKind::StreamInterrupted
    );

    let err2 = read_stream(
        client.get(&url).send().await.unwrap(),
        StreamFormat::OpenAiResponses,
        &mut |_| {},
    )
    .await
    .unwrap_err();
    assert_eq!(
        ByokErrorKind::classify(&err2),
        ByokErrorKind::StreamInterrupted
    );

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
