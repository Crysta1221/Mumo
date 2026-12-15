//! Streaming-only Responses API for ChatGPT plan usage.

use serde_json::{Value, json};

use super::Prompt;
use crate::byok::{
    PreparedTarget, http::siwc_error_from_code, stream::StreamItem,
    types::ERROR_PREFIX_STREAM_INTERRUPTED,
};

pub(super) fn body(target: &PreparedTarget, prompt: &Prompt<'_>) -> Value {
    // Only the supported SIWC fields; instructions do not belong in the input array.
    let mut body = json!({
        "model": target.model,
        "input": [{ "role": "user" }],
        "store": false,
        "stream": true,
    });
    if !prompt.system.trim().is_empty() {
        body["instructions"] = prompt.system.into();
    }
    body["input"][0]["content"] = if let Some(file) = prompt.attachment {
        let mut part = if file.is_pdf() {
            json!({"type": "input_file", "filename": file.name})
        } else {
            json!({"type": "input_image"})
        };
        let data_key = if file.is_pdf() {
            "file_data"
        } else {
            "image_url"
        };
        part[data_key] = file.data_url().into();
        Value::Array(vec![
            json!({"type": "input_text", "text": prompt.user}),
            part,
        ])
    } else {
        prompt.user.into()
    };
    body
}

pub(super) fn stream_item(val: &Value) -> StreamItem {
    let text = match val.get("type").and_then(Value::as_str) {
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
            let message = detail.or(code).unwrap_or("応答の生成に失敗しました。");
            return StreamItem::Error(message.to_string());
        }
        Some("response.incomplete") => {
            let reason = val
                .pointer("/response/incomplete_details/reason")
                .and_then(Value::as_str)
                .unwrap_or("incomplete");
            return StreamItem::Error(format!(
                "{ERROR_PREFIX_STREAM_INTERRUPTED}応答が途中で終了しました ({reason})。"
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
    };
    StreamItem::text(text)
}
