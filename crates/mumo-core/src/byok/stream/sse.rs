use serde_json::Value;

use crate::byok::http::siwc_error_from_code;
use crate::byok::providers::Protocol;

#[derive(Debug, PartialEq, Eq)]
pub(in crate::byok) enum StreamItem {
    Text(String),
    FinalText(String),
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

const MAX_EVENT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub(super) struct EventDecoder {
    data: String,
}

impl EventDecoder {
    pub(super) fn push(&mut self, format: Protocol, line: &str) -> Result<StreamItem, String> {
        if format == Protocol::Ollama {
            return Ok(parse_stream_line(format, line));
        }
        if line.is_empty() {
            let item = parse_stream_line(format, &self.data);
            self.data.clear();
            return Ok(item);
        }
        if let Some(field) = line
            .strip_prefix("data:")
            .or_else(|| (line == "data").then_some(""))
        {
            let value = field.strip_prefix(' ').unwrap_or(field);
            let separator = if self.data.is_empty() { "data:" } else { "\n" };
            if self.data.len() + separator.len() + value.len() > MAX_EVENT_BYTES {
                return Err("プロバイダーの応答イベントが大きすぎます。".into());
            }
            self.data.push_str(separator);
            self.data.push_str(value);
        }
        Ok(StreamItem::Skip)
    }
}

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
        return if format != Protocol::OpenAi {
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
        let mut lines = Vec::new();
        for part in chunk.split_inclusive(|byte| *byte == b'\n') {
            let complete = part.ends_with(b"\n");
            let bytes = if complete {
                &part[..part.len() - 1]
            } else {
                part
            };
            if bytes.len() > MAX_EVENT_BYTES - self.buf.len() {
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
