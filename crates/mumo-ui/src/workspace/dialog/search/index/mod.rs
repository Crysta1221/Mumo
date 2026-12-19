//! Bounded search index over persisted chat bodies.

use crate::components::first_match_byte_range;
use mumo_core::storage::{ChatMessage, ReplyBody, SessionFile, SessionStore};
use std::collections::HashMap;

const CONTEXT_BEFORE_CHARS: usize = 16;
const CONTEXT_AFTER_CHARS: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BodyMatch {
    pub(super) message_id: String,
    pub(super) excerpt: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct IndexedMessageText {
    message_id: String,
    text: String,
}

// Reuse recent history across keystrokes, but never retain the entire archive.
const BODY_CACHE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub(super) struct BodyCache {
    lines: HashMap<String, Vec<IndexedMessageText>>,
    bytes: usize,
}

impl BodyCache {
    fn search<E>(
        &mut self,
        id: &str,
        query: &str,
        lower: &str,
        load: impl FnOnce() -> Result<Vec<IndexedMessageText>, E>,
    ) -> Result<Option<BodyMatch>, E> {
        if let Some(lines) = self.lines.get(id) {
            return Ok(find_match(lines, query, lower));
        }
        let lines = load()?;
        let found = find_match(&lines, query, lower);
        let cost = lines.capacity() * size_of::<IndexedMessageText>()
            + lines
                .iter()
                .map(|entry| entry.message_id.capacity() + entry.text.capacity())
                .sum::<usize>()
            + id.len();
        if cost <= BODY_CACHE_BYTES - self.bytes {
            self.bytes += cost;
            self.lines.insert(id.to_owned(), lines);
        }
        Ok(found)
    }
}

fn find_match(lines: &[IndexedMessageText], query: &str, lower: &str) -> Option<BodyMatch> {
    lines.iter().find_map(|entry| {
        if let Some(first) = first_match_byte_range(&entry.text, query).first() {
            return Some(BodyMatch {
                message_id: entry.message_id.clone(),
                excerpt: slice_context(&entry.text, first.start, first.end),
            });
        }
        // String lowercasing also handles contextual forms such as Greek final sigma.
        entry
            .text
            .to_lowercase()
            .contains(lower)
            .then(|| BodyMatch {
                message_id: entry.message_id.clone(),
                excerpt: slice_context(&entry.text, 0, entry.text.len().min(60)),
            })
    })
}

fn slice_context(text: &str, match_start_byte: usize, match_end_byte: usize) -> String {
    let start_byte = text[..text.ceil_char_boundary(match_start_byte)]
        .char_indices()
        .rev()
        .nth(CONTEXT_BEFORE_CHARS - 1)
        .map_or(0, |(offset, _)| offset);
    let end = text.ceil_char_boundary(match_end_byte);
    let end_byte = text[end..]
        .char_indices()
        .nth(CONTEXT_AFTER_CHARS)
        .map_or(text.len(), |(offset, _)| end + offset);
    let mut out = String::new();
    if start_byte > 0 {
        out.push('…');
    }
    out.push_str(&text[start_byte..end_byte]);
    if end_byte < text.len() {
        out.push('…');
    }
    out
}

fn extract_session_texts(file: &SessionFile) -> Vec<IndexedMessageText> {
    let mut out = Vec::new();
    for msg in &file.messages {
        let message_id = msg.id().to_owned();
        match msg {
            ChatMessage::User {
                text, attachment, ..
            } => {
                if !text.trim().is_empty() {
                    out.push(IndexedMessageText {
                        message_id,
                        text: text.clone(),
                    });
                } else if let Some(name) = attachment.as_ref().and_then(|a| a["name"].as_str())
                    && !name.trim().is_empty()
                {
                    out.push(IndexedMessageText {
                        message_id,
                        text: name.to_owned(),
                    });
                }
            }
            ChatMessage::Assistant {
                reply: Some(reply), ..
            } => {
                let mut buf = Vec::new();
                match reply.body() {
                    ReplyBody::Document(doc) => {
                        for block in doc.pages().flat_map(|page| page.blocks()) {
                            buf.extend(block.translation().map(str::to_owned));
                        }
                    }
                    ReplyBody::Translation(translation) => {
                        buf.extend(translation.text().map(str::to_owned));
                        buf.extend(translation.back().map(str::to_owned));
                        for note in translation.notes().iter() {
                            let term = note.term().unwrap_or_default();
                            let text = note.text().unwrap_or_default();
                            if !term.is_empty() || !text.is_empty() {
                                buf.push(format!("{term}{text}"));
                            }
                        }
                    }
                    ReplyBody::Answer(answer) => buf.extend(answer.markdown().map(str::to_owned)),
                    ReplyBody::Correction(correction) => {
                        buf.extend(correction.level_label().map(str::to_owned));
                        buf.extend(correction.verdict().map(str::to_owned));
                        for feedback in correction.feedback() {
                            let lead = feedback.lead().unwrap_or_default();
                            let text = feedback.text().unwrap_or_default();
                            buf.push(format!("{lead} {text}"));
                        }
                        for card in correction.cards().into_iter().flatten() {
                            buf.extend(card.clean_text().map(str::to_owned));
                            for note in card.notes().iter() {
                                let term = note.term().unwrap_or_default();
                                let text = note.text().unwrap_or_default();
                                buf.push(format!("{term}{text}"));
                            }
                        }
                    }
                    ReplyBody::Quiz(quiz) => {
                        buf.extend(quiz.prompt().map(str::to_owned));
                        buf.extend(quiz.choices().map(str::to_owned));
                        buf.extend(quiz.explanation().map(str::to_owned));
                    }
                    ReplyBody::Error(error) => {
                        buf.extend(
                            error
                                .message()
                                .or_else(|| error.legacy_error())
                                .map(str::to_owned),
                        );
                    }
                    ReplyBody::Other => {}
                }
                let joined = buf
                    .into_iter()
                    .filter(|s| !s.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                if !joined.is_empty() {
                    out.push(IndexedMessageText {
                        message_id,
                        text: joined,
                    });
                }
            }
            ChatMessage::Assistant { reply: None, .. } => {}
        }
    }
    for entry in &mut out {
        if !entry.text.contains(char::is_whitespace) {
            continue;
        }
        let mut normalized = String::with_capacity(entry.text.len());
        for word in entry.text.split_whitespace() {
            if !normalized.is_empty() {
                normalized.push(' ');
            }
            normalized.push_str(word);
        }
        entry.text = normalized;
    }
    out
}

pub(super) fn read_batch(
    mut cache: BodyCache,
    store: &SessionStore,
    batch: Vec<String>,
    needle: &str,
) -> (BodyCache, Vec<(String, BodyMatch)>, usize) {
    let lower = needle.to_lowercase();
    let mut hits = Vec::new();
    let mut failed = 0usize;
    for id in batch {
        match cache.search(&id, needle, &lower, || {
            store
                .load_for_search(&id)
                .map(|file| extract_session_texts(&file))
        }) {
            Ok(Some(matched)) => hits.push((id, matched)),
            Ok(None) => {}
            Err(_) => failed += 1,
        }
    }
    (cache, hits, failed)
}

#[cfg(test)]
mod tests;
