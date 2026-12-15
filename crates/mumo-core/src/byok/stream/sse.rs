use serde_json::Value;

use crate::byok::http::siwc_error_from_code;
use crate::byok::providers::Protocol;

#[derive(Debug, PartialEq, Eq)]
pub(in crate::byok) enum StreamItem {
    Text(String),
    Done,
    Error(String),
    Skip,
}

impl StreamItem {
    pub(in crate::byok) fn text(text: String) -> Self {
        if text.is_empty() {
            Self::Skip
        } else {
            Self::Text(text)
        }
    }
}

/// Interprets one line of a streamed response. OpenAI-style, Anthropic and Gemini (`alt=sse`) send server-sent
/// events (`data: {...}`, other fields are ignored); Ollama sends one JSON object per line.
pub(super) fn parse_stream_line(format: Protocol, line: &str) -> StreamItem {
    let line = line.trim();
    if line.is_empty() {
        return StreamItem::Skip;
    }
    let payload = if format == Protocol::Ollama {
        line
    } else {
        match line.strip_prefix("data:") {
            Some(rest) => rest.trim(),
            None => return StreamItem::Skip,
        }
    };
    if payload == "[DONE]" {
        return if format == Protocol::OpenAiResponses {
            // OpenAI Responses API completion is signalled strictly by `response.completed`.
            StreamItem::Skip
        } else {
            StreamItem::Done
        };
    }
    let Ok(val) = serde_json::from_str::<Value>(payload) else {
        return StreamItem::Skip;
    };
    if let Some(err) = val.get("error") {
        let code = err.get("code").and_then(Value::as_str);
        let detail = err
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| err.as_str());
        if let Some(code) = code
            && let Some(msg) = siwc_error_from_code(code, detail)
        {
            return StreamItem::Error(msg);
        }
        let message = detail.unwrap_or("ストリームの途中でエラーが返されました。");
        return StreamItem::Error(message.to_string());
    }

    format.stream_item(&val)
}

/// Cuts a byte stream into lines. A chunk may end in the middle of a line, or of a multibyte character, so bytes are
/// kept until the newline arrives.
#[derive(Default)]
pub(super) struct LineSplitter {
    buf: Vec<u8>,
}

impl LineSplitter {
    pub(super) fn push(&mut self, chunk: &[u8]) -> Result<Vec<String>, String> {
        // Only a single event is bounded; long responses can still stream.
        const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
        let mut lines = Vec::new();
        for part in chunk.split_inclusive(|byte| *byte == b'\n') {
            let complete = part.ends_with(b"\n");
            let bytes = if complete {
                &part[..part.len() - 1]
            } else {
                part
            };
            if bytes.len() > MAX_LINE_BYTES - self.buf.len() {
                return Err("プロバイダーの応答行が大きすぎます。".into());
            }
            self.buf.extend_from_slice(bytes);
            if complete {
                lines.push(
                    String::from_utf8_lossy(&self.buf)
                        .trim_end_matches('\r')
                        .to_string(),
                );
                self.buf.clear();
            }
        }
        Ok(lines)
    }

    pub(super) fn finish(&mut self) -> Option<String> {
        if self.buf.is_empty() {
            return None;
        }
        let rest = String::from_utf8_lossy(&self.buf)
            .trim_end_matches('\r')
            .to_string();
        self.buf.clear();
        Some(rest)
    }
}
