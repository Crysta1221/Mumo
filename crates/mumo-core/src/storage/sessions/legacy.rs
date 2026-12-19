//! Read old session files without changing their on-disk schema.

use std::{io, path::Path};

use serde_json::{Map, Value, json};

use super::{ChatMessage, SessionFile};
use crate::storage::{atomic, invalid_data, session_pdfs::is_hyphenated_id};

pub(super) fn read_session(path: &Path, id: &str) -> io::Result<SessionFile> {
    let mut session: SessionFile = atomic::read_json(path)?;
    if session.id != id {
        return Err(invalid_data("Session ID does not match its file name"));
    }
    session.updated_at = Some(session.updated_at.unwrap_or(session.created_at));
    session
        .messages
        .retain(|message| !matches!(message, ChatMessage::Assistant { reply: None, .. }));
    for message in &mut session.messages {
        match message {
            ChatMessage::Assistant {
                reply: Some(reply),
                model_ref,
                ..
            } => {
                normalize_reply(reply.wire_mut())?;
                if let Some(reply) = reply.translation() {
                    // Both reply formats carry the actual model, even if an early GPUI
                    // build wrote the pre-routing model on the assistant message.
                    if let Some(reference) = reply.model_ref().filter(|value| !value.is_empty()) {
                        *model_ref = Some(reference.to_owned());
                    } else if let (Some(provider), Some(model)) =
                        (reply.provider_id(), reply.model_id())
                        && !provider.is_empty()
                        && !model.is_empty()
                    {
                        *model_ref = Some(format!("{provider}:{model}"));
                    }
                }
            }
            ChatMessage::User {
                id: message_id,
                attachment,
                extra,
                ..
            } => {
                if attachment.is_none()
                    && extra
                        .get("image")
                        .is_some_and(|image| valid_attachment(image, id, message_id))
                {
                    *attachment = extra.remove("image");
                }
                // Early GPUI builds wrote the same on-disk PDF location under `pdfRef`.
                if let Some(object) = attachment.as_mut().and_then(Value::as_object_mut)
                    && object.get("mimeType").and_then(Value::as_str) == Some("application/pdf")
                    && !object.contains_key("storage")
                    && let Some(location) = object.remove("pdfRef")
                {
                    object.insert("storage".into(), location);
                }
                if attachment
                    .as_ref()
                    .is_some_and(|value| !valid_attachment(value, id, message_id))
                {
                    *attachment = None;
                }
            }
            ChatMessage::Assistant { reply: None, .. } => {
                unreachable!("incomplete replies were removed")
            }
        }
    }
    Ok(session)
}

fn valid_attachment(attachment: &Value, session_id: &str, message_id: &str) -> bool {
    const MAX_ENCODED_BYTES: usize = (10 * 1024 * 1024_usize).div_ceil(3) * 4;
    if !attachment.get("name").is_some_and(Value::is_string) {
        return false;
    }
    let kind = attachment["mimeType"].as_str();
    if kind == Some("text/plain") {
        return attachment["large"].is_boolean()
            && attachment["size"]
                .as_u64()
                .is_some_and(|n| (1..=1024 * 1024).contains(&n));
    }
    if kind == Some("application/pdf") && attachment.get("storage").is_some() {
        let storage = &attachment["storage"];
        return is_hyphenated_id(session_id)
            && is_hyphenated_id(message_id)
            && storage["sessionId"] == session_id
            && storage["messageId"] == message_id
            && attachment["size"].as_u64().is_some_and(|size| size > 0);
    }
    matches!(
        kind,
        Some("image/png" | "image/jpeg" | "image/webp" | "image/gif" | "application/pdf")
    ) && attachment["data"]
        .as_str()
        .is_some_and(|data| !data.is_empty() && data.len() <= MAX_ENCODED_BYTES)
}

fn normalize_reply(reply: &mut Value) -> io::Result<()> {
    let reply = reply
        .as_object_mut()
        .ok_or_else(|| invalid_data("Invalid session reply"))?;
    let kind = reply
        .get("type")
        .filter(|kind| !kind.is_null())
        .or_else(|| reply.get("kind"))
        .and_then(Value::as_str)
        .ok_or_else(|| invalid_data("Missing session reply type"))?
        .to_owned();
    match kind.as_str() {
        "translation" => {
            if !reply.get("text").is_some_and(Value::is_string)
                || !reply.get("notes").is_some_and(Value::is_array)
            {
                return Err(invalid_data("Invalid translation reply"));
            }
            if !reply.get("source").is_some_and(Value::is_string) {
                let source = reply
                    .get("detectedLanguage")
                    .and_then(Value::as_str)
                    .unwrap_or("自動判定");
                reply.insert("source".into(), json!(source));
            }
            for field in ["target", "style"] {
                if !reply.get(field).is_some_and(Value::is_string) {
                    reply.insert(field.into(), json!(""));
                }
            }
        }
        "answer" if !reply.get("markdown").is_some_and(Value::is_string) => {
            let markdown = reply
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid_data("Invalid Markdown reply"))?;
            reply.insert("markdown".into(), json!(markdown));
        }
        "correction" if !reply.get("cards").is_some_and(Value::is_array) => {
            migrate_correction(reply)?
        }
        _ => {}
    }
    reply.insert("type".into(), json!(kind));
    Ok(())
}

fn migrate_correction(reply: &mut Map<String, Value>) -> io::Result<()> {
    let field = |key| {
        reply
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| invalid_data("Invalid legacy correction reply"))
    };
    let (before, removed, added, after, note) = (
        field("before")?,
        field("removed")?,
        field("added")?,
        field("after")?,
        field("note")?,
    );
    let has_edit = !removed.is_empty() || !added.is_empty();
    let mark = if has_edit { "warn" } else { "good" };
    let segments: Vec<_> = [
        ("equal", before),
        ("del", removed),
        ("ins", added),
        ("equal", after),
    ]
    .into_iter()
    .filter(|(_, text)| !text.is_empty())
    .map(|(kind, text)| json!({"type": kind, "text": text}))
    .collect();
    let feedback = if note.is_empty() {
        Vec::new()
    } else {
        vec![json!({"mark": mark, "lead": "ポイント:", "text": note})]
    };
    let fields = json!({
        "sourceText": format!("{before}{removed}{after}"),
        "levelLabel": "添削履歴",
        "verdict": if note.is_empty() { "過去の添削データです。" } else { note },
        "axes": [
            {"key": "grammar", "name": "文法・語法", "mark": mark, "score": if has_edit { 3 } else { 4 }},
            {"key": "naturalness", "name": "自然な表現", "mark": "good", "score": 4},
            {"key": "tone", "name": "トーン", "mark": "good", "score": 4},
            {"key": "clarity", "name": "伝わりやすさ", "mark": "good", "score": 4}
        ],
        "feedback": feedback,
        "cards": [{"tab": "修正案", "cleanText": format!("{before}{added}{after}"), "segments": segments, "notes": []}]
    });
    if let Value::Object(fields) = fields {
        reply.extend(fields);
    }
    Ok(())
}
