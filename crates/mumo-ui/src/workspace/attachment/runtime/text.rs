use super::{AppPaths, RunTurnInput, TurnEvent, TurnResult};
use mumo_core::harness::{turn::byok_run_turn, types::HarnessReplyOutput};
use tokio::sync::mpsc::UnboundedSender;

const LIMIT: usize = 3000;

pub(super) fn validate(bytes: &mut Vec<u8>) -> Result<bool, String> {
    if bytes.starts_with(b"\xef\xbb\xbf") {
        bytes.drain(..3);
    }
    let body = std::str::from_utf8(bytes).map_err(|_| super::unsupported())?;
    if body.trim().is_empty()
        || body.starts_with("%PDF-")
        || body
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t' | '\u{c}'))
    {
        return Err(super::unsupported());
    }
    Ok(super::screen::sensitive_text(body))
}

pub(super) fn large(text: &str) -> bool {
    text.lines().nth(80).is_some() || text.chars().nth(LIMIT).is_some()
}

// Keep separators in their original chunks, including CRLF and blank lines.
pub(super) fn chunks(mut text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    while let Some((end, _)) = text.char_indices().nth(LIMIT) {
        let head = &text[..end];
        let split = head
            .rfind("\n\n")
            .map(|i| i + 2)
            .filter(|&i| i >= end / 2)
            .or_else(|| head.rfind('\n').map(|i| i + 1))
            .or_else(|| head.rfind(char::is_whitespace).filter(|&i| i > 0))
            .unwrap_or(end);
        parts.push(&text[..split]);
        text = &text[split..];
    }
    if !text.is_empty() {
        parts.push(text);
    }
    parts
}

pub(in super::super::super) async fn run_text(
    paths: &AppPaths,
    mut input: RunTurnInput,
    tx: UnboundedSender<TurnEvent>,
) -> Result<TurnResult, String> {
    input.auto_mode = false;
    if !large(&input.text) {
        return byok_run_turn(paths, input, tx).await.map(Into::into);
    }
    input.mode_targets.translate.show_notes = false;
    input.history.clear();
    let source = std::mem::take(&mut input.text);
    let parts = chunks(&source);
    let mut result = None;
    let mut body = String::new();
    let error = ui_text!("workspace.attachment.failed");
    for (index, part) in parts.iter().enumerate() {
        if part.trim().is_empty() {
            body.push_str(part);
        } else {
            input.text = part.trim().to_owned();
            let output = byok_run_turn(paths, input.clone(), tx.clone()).await?;
            let HarnessReplyOutput::Translation { text, .. } = &output.reply else {
                return Err(error.into());
            };
            body.push_str(&part[..part.len() - part.trim_start().len()]);
            body.push_str(text.trim());
            body.push_str(&part[part.trim_end().len()..]);
            result.get_or_insert(output);
        }
        let _ = tx.send(TurnEvent::DocumentProgress {
            completed: index + 1,
            total: parts.len(),
        });
    }
    let mut output = result.ok_or(error)?;
    if let HarnessReplyOutput::Translation {
        text, source_text, ..
    } = &mut output.reply
    {
        *text = body;
        *source_text = Some(source);
    }
    Ok(output.into())
}
