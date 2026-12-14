mod view;

use super::super::Workspace;
use super::{Dialog, Page};
use crate::components::{SmoothScrollExt, scroll_to_smooth_item};
use crate::{
    assets::{PhosphorIcon as I, icon, spinning_svg},
    components::{
        DialogSize, first_match_byte_range, highlight_band_text, match_byte_ranges, mumo_dialog,
        shortcut_badge,
    },
    composer::mode_icon,
    motion::{hover_bg, rgba_alpha},
};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window,
    base::{Scrollbar, TestSupportExt as _, input::Input},
    canvas, div, point,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    storage::{ChatMessage, Session, SessionFile},
    theme::mode_palette,
};

use std::collections::HashMap;

const SEARCH_READ_BATCH: usize = 32;
const SEARCH_RESULT_PAGE: usize = 30;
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

pub(super) struct SearchState {
    scroll: ScrollHandle,
    selected: Option<String>,
    limit: usize,
    reading: bool,
    cache: BodyCache,
    matches: HashMap<String, BodyMatch>,
    failed_count: usize,
    query: String,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            scroll: ScrollHandle::new(),
            selected: None,
            limit: SEARCH_RESULT_PAGE,
            reading: false,
            cache: BodyCache::default(),
            matches: HashMap::new(),
            failed_count: 0,
            query: String::new(),
        }
    }
}

impl SearchState {
    pub(super) fn reset_results(&mut self) {
        self.query.clear();
        self.matches.clear();
        self.failed_count = 0;
        self.selected = None;
        self.limit = SEARCH_RESULT_PAGE;
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    pub(super) fn active_index(&self, results: &[SearchHit<'_>], query: &str) -> Option<usize> {
        self.selected
            .as_ref()
            .and_then(|selected| results.iter().position(|hit| &hit.session.id == selected))
            .or_else(|| (!query.trim().is_empty() && !results.is_empty()).then_some(0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchEmptyState {
    HistoryEmpty,
    ReadFailed,
    NoResults,
}

fn search_empty_state(sessions_empty: bool, failed_count: usize, query: &str) -> SearchEmptyState {
    if sessions_empty {
        SearchEmptyState::HistoryEmpty
    } else if !query.trim().is_empty() && failed_count > 0 {
        SearchEmptyState::ReadFailed
    } else {
        SearchEmptyState::NoResults
    }
}

// Reuse recent history across keystrokes, but never retain the entire archive.
const BODY_CACHE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default)]
struct BodyCache {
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

impl Workspace {
    pub(super) fn load_search_bodies(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self
            .dialog
            .as_mut()
            .filter(|dialog| matches!(dialog.page, Page::Search))
        else {
            return;
        };
        let Some(entry) = dialog.entry.as_ref() else {
            return;
        };
        let query = entry.read(cx).value().trim().to_owned();
        if dialog.search.reading || query.is_empty() || self.sessions.is_empty() {
            return;
        }
        let search_id = entry.entity_id();
        let ids: Vec<_> = self
            .sessions
            .iter()
            .map(|session| session.id.clone())
            .collect();
        let mut cache = std::mem::take(&mut dialog.search.cache);
        dialog.search.reading = true;
        dialog.search.failed_count = 0;
        dialog.search.query.clone_from(&query);
        let store = self.services.sessions.clone();
        let runtime = self.services.runtime.clone();
        cx.spawn_in(window, async move |view, cx| {
            for (index, batch) in ids.chunks(SEARCH_READ_BATCH).enumerate() {
                let batch = batch.to_vec();
                let batch_len = batch.len();
                let store = store.clone();
                let needle = query.clone();
                let batch_result = runtime
                    .spawn_blocking(move || {
                        let lower = needle.to_lowercase();
                        let mut hits = Vec::new();
                        let mut failed = 0usize;
                        for id in batch {
                            match cache.search(&id, &needle, &lower, || {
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
                    })
                    .await;
                let (returned, hits, failed) = match batch_result {
                    Ok(output) => output,
                    Err(_) => (BodyCache::default(), Vec::new(), batch_len),
                };
                cache = returned;
                let more = (index + 1) * SEARCH_READ_BATCH < ids.len();
                let keep_loading = view
                    .update_in(cx, |this, window, cx| {
                        let Some(dialog) = &mut this.dialog else {
                            return false;
                        };
                        let Some(entry) = dialog
                            .entry
                            .as_ref()
                            .filter(|entry| entry.entity_id() == search_id)
                        else {
                            return false;
                        };
                        // Coalesce edits while a batch runs. Only one reader owns the cache.
                        let changed =
                            dialog.search.query != query || entry.read(cx).value().trim() != query;
                        if !changed {
                            dialog.search.matches.extend(hits);
                            dialog.search.failed_count += failed;
                        }
                        let keep_loading = more && !changed;
                        dialog.search.reading = keep_loading;
                        if !keep_loading {
                            dialog.search.cache = std::mem::take(&mut cache);
                        }
                        if changed {
                            this.load_search_bodies(window, cx);
                        }
                        cx.notify();
                        keep_loading
                    })
                    .unwrap_or(false);
                if !keep_loading {
                    break;
                }
            }
        })
        .detach();
    }
}

pub(super) struct SearchHit<'a> {
    pub(super) session: &'a Session,
    pub(super) excerpt: Option<&'a str>,
    pub(super) message_id: Option<&'a str>,
}

impl Dialog {
    pub(super) fn search_results<'a>(
        &'a self,
        workspace: &'a Workspace,
        query: &str,
    ) -> Vec<SearchHit<'a>> {
        let needle = query.trim();
        if needle.is_empty() {
            return workspace
                .sessions
                .iter()
                .map(|session| SearchHit {
                    session,
                    excerpt: None,
                    message_id: None,
                })
                .collect();
        }
        let lower_needle = needle.to_lowercase();
        let mut results = Vec::new();
        for session in &workspace.sessions {
            let body_match = (self.search.query == needle)
                .then(|| self.search.matches.get(&session.id))
                .flatten();
            let in_title = !first_match_byte_range(&session.title, needle).is_empty()
                || session.title.to_lowercase().contains(&lower_needle);
            if in_title {
                results.push(SearchHit {
                    session,
                    excerpt: body_match.map(|matched| matched.excerpt.as_str()),
                    message_id: body_match.map(|matched| matched.message_id.as_str()),
                });
                continue;
            }
            if let Some(matched) = body_match {
                results.push(SearchHit {
                    session,
                    excerpt: Some(matched.excerpt.as_str()),
                    message_id: Some(matched.message_id.as_str()),
                });
            }
        }
        results
    }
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
                match reply["type"].as_str() {
                    Some("document") => {
                        for page in reply["pages"].as_array().into_iter().flatten() {
                            for block in page["blocks"].as_array().into_iter().flatten() {
                                if let Some(t) = block["translation"].as_str() {
                                    buf.push(t.to_owned());
                                }
                            }
                        }
                    }
                    Some("translation") => {
                        if let Some(t) = reply["text"].as_str() {
                            buf.push(t.to_owned());
                        }
                        if let Some(b) = reply["back"].as_str() {
                            buf.push(b.to_owned());
                        }
                        for note in reply["notes"].as_array().into_iter().flatten() {
                            let term = note["term"].as_str().unwrap_or("");
                            let txt = note["text"].as_str().unwrap_or("");
                            if !term.is_empty() || !txt.is_empty() {
                                buf.push(format!("{term}{txt}"));
                            }
                        }
                    }
                    Some("answer") => {
                        if let Some(md) = reply["markdown"].as_str() {
                            buf.push(md.to_owned());
                        }
                    }
                    Some("correction") => {
                        if let Some(l) = reply["levelLabel"].as_str() {
                            buf.push(l.to_owned());
                        }
                        if let Some(v) = reply["verdict"].as_str() {
                            buf.push(v.to_owned());
                        }
                        for fb in reply["feedback"].as_array().into_iter().flatten() {
                            let lead = fb["lead"].as_str().unwrap_or("");
                            let txt = fb["text"].as_str().unwrap_or("");
                            buf.push(format!("{lead} {txt}"));
                        }
                        for card in reply["cards"].as_array().into_iter().flatten() {
                            if let Some(c) = card["cleanText"].as_str() {
                                buf.push(c.to_owned());
                            }
                            for note in card["notes"].as_array().into_iter().flatten() {
                                let term = note["term"].as_str().unwrap_or("");
                                let txt = note["text"].as_str().unwrap_or("");
                                buf.push(format!("{term}{txt}"));
                            }
                        }
                    }
                    Some("quiz") => {
                        if let Some(p) = reply["prompt"].as_str() {
                            buf.push(p.to_owned());
                        }
                        for ch in reply["choices"].as_array().into_iter().flatten() {
                            if let Some(c) = ch.as_str() {
                                buf.push(c.to_owned());
                            }
                        }
                        if let Some(exp) = reply["explain"].as_str() {
                            buf.push(exp.to_owned());
                        }
                    }
                    Some("error") => {
                        if let Some(m) = reply["message"]
                            .as_str()
                            .or_else(|| reply["error"].as_str())
                        {
                            buf.push(m.to_owned());
                        }
                    }
                    _ => {}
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

#[cfg(test)]
mod tests {
    use super::*;
    use mumo_core::storage::Mode;
    use serde_json::json;
    use std::collections::BTreeMap;

    fn indexed(id: &str, text: &str) -> IndexedMessageText {
        IndexedMessageText {
            message_id: id.into(),
            text: text.into(),
        }
    }

    #[test]
    fn edits_invalidate_pending_batches_even_when_the_query_is_retyped() {
        let mut state = SearchState {
            query: "test".into(),
            failed_count: 2,
            ..Default::default()
        };
        state.matches.insert(
            "a".into(),
            BodyMatch {
                message_id: "m1".into(),
                excerpt: "test".into(),
            },
        );
        state.reset_results();
        assert!(state.matches.is_empty());
        assert_eq!(state.failed_count, 0);
        assert_ne!(state.query, "test");
    }

    #[test]
    fn repeated_queries_reuse_text_and_oversized_entries_still_match() {
        let mut cache = BodyCache::default();
        let hit = cache
            .search::<&str>("1", "猫", "猫", || Ok(vec![indexed("m1", "犬と猫")]))
            .unwrap();
        assert_eq!(
            hit,
            Some(BodyMatch {
                message_id: "m1".into(),
                excerpt: "犬と猫".into(),
            })
        );
        assert!(
            cache
                .search::<&str>("1", "鳥", "鳥", || panic!("reloaded"))
                .unwrap()
                .is_none()
        );
        let hit = cache
            .search::<&str>("2", "a", "a", || {
                Ok(vec![indexed("m2", &"a".repeat(BODY_CACHE_BYTES))])
            })
            .unwrap();
        assert_eq!(
            hit,
            Some(BodyMatch {
                message_id: "m2".into(),
                excerpt: format!("{}…", "a".repeat(61)),
            })
        );
        assert!(!cache.lines.contains_key("2"));
    }

    #[test]
    fn body_search_returns_error_on_load_failure_and_distinguishes_from_zero_results() {
        let mut cache = BodyCache::default();
        let err = cache.search::<&str>("bad", "hello", "hello", || Err("io failure"));
        assert_eq!(err, Err("io failure"));
        assert!(!cache.lines.contains_key("bad"));

        assert_eq!(
            search_empty_state(false, 1, "hello"),
            SearchEmptyState::ReadFailed
        );
        assert_eq!(
            search_empty_state(false, 0, "hello"),
            SearchEmptyState::NoResults
        );
        assert_eq!(
            search_empty_state(true, 0, "hello"),
            SearchEmptyState::HistoryEmpty
        );
        assert_eq!(
            search_empty_state(false, 2, "   "),
            SearchEmptyState::NoResults
        );
    }

    #[test]
    fn body_search_resolves_target_message_id_in_long_session() {
        let file = SessionFile {
            id: "s1".into(),
            title: "Long session".into(),
            created_at: 0,
            updated_at: None,
            messages: vec![
                ChatMessage::User {
                    id: "u1".into(),
                    mode: Mode::Translate,
                    text: "early needle phrase".into(),
                    attachment: None,
                    extra: BTreeMap::new(),
                },
                ChatMessage::Assistant {
                    id: "a1".into(),
                    mode: Mode::Translate,
                    model_ref: None,
                    reply: Some(json!({"type": "translation", "text": "後の訳文"})),
                    extra: BTreeMap::new(),
                },
            ],
            extra: BTreeMap::new(),
        };
        let texts = extract_session_texts(&file);
        let early = find_match(&texts, "needle", "needle").unwrap();
        assert_eq!(early.message_id, "u1");
        let reply = find_match(&texts, "訳文", "訳文").unwrap();
        assert_eq!(reply.message_id, "a1");
    }

    #[test]
    fn excerpts_keep_unicode_context_on_both_sides() {
        let text = format!("{}猫{}", "鳥".repeat(17), "🐈".repeat(61));
        assert_eq!(
            slice_context(&text, 51, 54),
            format!("…{}猫{}…", "鳥".repeat(16), "🐈".repeat(60))
        );
        assert_eq!(slice_context("猫🐈", 0, 2), "猫🐈");
    }
}
