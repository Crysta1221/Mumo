use serde_json::Value;

use crate::byok::http::siwc_error_from_code;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::byok) enum StreamFormat {
    OpenAi,
    OpenAiResponses,
    Anthropic,
    Gemini,
    Ollama,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum StreamItem {
    Text(String),
    Done,
    Error(String),
    Skip,
}

/// Interprets one line of a streamed response. OpenAI-style, Anthropic and Gemini (`alt=sse`) send server-sent
/// events (`data: {...}`, other fields are ignored); Ollama sends one JSON object per line.
pub(super) fn parse_stream_line(format: StreamFormat, line: &str) -> StreamItem {
    let line = line.trim();
    if line.is_empty() {
        return StreamItem::Skip;
    }
    let payload = if format == StreamFormat::Ollama {
        line
    } else {
        match line.strip_prefix("data:") {
            Some(rest) => rest.trim(),
            None => return StreamItem::Skip,
        }
    };
    if payload == "[DONE]" {
        return if format == StreamFormat::OpenAiResponses {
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

    let text = match format {
        StreamFormat::OpenAi => match val.pointer("/choices/0/delta/content") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(parts)) => parts
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect(),
            _ => String::new(),
        },
        StreamFormat::OpenAiResponses => match val.get("type").and_then(Value::as_str) {
            Some("response.output_text.delta") => val
                .get("delta")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            Some("response.completed") => return StreamItem::Done,
            Some("response.failed") => {
                let code = val.pointer("/response/error/code").and_then(Value::as_str);
                let detail = val
                    .pointer("/response/error/message")
                    .and_then(Value::as_str);
                if let Some(code) = code
                    && let Some(msg) = siwc_error_from_code(code, detail)
                {
                    return StreamItem::Error(msg);
                }
                let message = detail
                    .or(code)
                    .unwrap_or("応答の生成に失敗しました。");
                return StreamItem::Error(message.to_string());
            }
            Some("response.incomplete") => {
                let reason = val
                    .pointer("/response/incomplete_details/reason")
                    .and_then(Value::as_str)
                    .unwrap_or("incomplete");
                return StreamItem::Error(format!(
                    "MUMO_STREAM_INTERRUPTED:応答が途中で終了しました ({reason})。"
                ));
            }
            Some("error") => {
                let code = val.get("code").and_then(Value::as_str);
                let detail = val.get("message").and_then(Value::as_str);
                if let Some(code) = code
                    && let Some(msg) = siwc_error_from_code(code, detail)
                {
                    return StreamItem::Error(msg);
                }
                let message = detail
                    .or(code)
                    .unwrap_or("ストリームの途中でエラーが返されました。");
                return StreamItem::Error(message.to_string());
            }
            _ => String::new(),
        },
        StreamFormat::Anthropic => match val.get("type").and_then(Value::as_str) {
            Some("message_stop") => return StreamItem::Done,
            Some("content_block_delta")
                if val.pointer("/delta/type").and_then(Value::as_str) == Some("text_delta") =>
            {
                val.pointer("/delta/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            }
            _ => String::new(),
        },
        StreamFormat::Gemini => val
            .pointer("/candidates/0/content/parts")
            .and_then(Value::as_array)
            .map(|parts| {
                parts
                    .iter()
                    // Thought summaries are marked and are not part of the answer.
                    .filter(|p| p.get("thought").and_then(Value::as_bool) != Some(true))
                    .filter_map(|p| p.get("text").and_then(Value::as_str))
                    .collect::<String>()
            })
            .unwrap_or_default(),
        StreamFormat::Ollama => {
            let text = val
                .pointer("/message/content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if text.is_empty() && val.get("done").and_then(Value::as_bool) == Some(true) {
                return StreamItem::Done;
            }
            text
        }
    };
    if text.is_empty() {
        StreamItem::Skip
    } else {
        StreamItem::Text(text)
    }
}

/// Cuts a byte stream into lines. A chunk may end in the middle of a line, or of a multibyte character, so bytes are
/// kept until the newline arrives.
#[derive(Default)]
pub(super) struct LineSplitter {
    buf: Vec<u8>,
}

impl LineSplitter {
    pub(super) fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(chunk);
        let mut lines = Vec::new();
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=pos).collect();
            let text = String::from_utf8_lossy(&line[..line.len() - 1]);
            lines.push(text.trim_end_matches('\r').to_string());
        }
        lines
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
