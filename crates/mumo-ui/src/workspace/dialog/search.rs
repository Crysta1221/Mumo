mod index;
mod view;

use index::{BodyCache, BodyMatch};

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
use mumo_core::{storage::Session, theme::mode_palette};

use std::collections::HashMap;

const SEARCH_READ_BATCH: usize = 32;
const SEARCH_RESULT_PAGE: usize = 30;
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
                    .spawn_blocking(move || index::read_batch(cache, &store, batch, &needle))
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

#[cfg(test)]
mod tests;
