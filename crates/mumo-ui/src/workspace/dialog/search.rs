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

pub(super) struct SearchState {
    scroll: ScrollHandle,
    selected: Option<String>,
    limit: usize,
    reading: bool,
    cache: BodyCache,
    excerpts: HashMap<String, String>,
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
            excerpts: HashMap::new(),
            query: String::new(),
        }
    }
}

impl SearchState {
    pub(super) fn reset_results(&mut self) {
        self.query.clear();
        self.excerpts.clear();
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

// Reuse recent history across keystrokes, but never retain the entire archive.
const BODY_CACHE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default)]
struct BodyCache {
    lines: HashMap<String, Vec<String>>,
    bytes: usize,
}

impl BodyCache {
    fn search(
        &mut self,
        id: &str,
        query: &str,
        lower: &str,
        load: impl FnOnce() -> Vec<String>,
    ) -> Option<String> {
        if let Some(lines) = self.lines.get(id) {
            return find_excerpt(lines, query, lower);
        }
        let lines = load();
        let excerpt = find_excerpt(&lines, query, lower);
        let cost = lines.capacity() * size_of::<String>()
            + lines.iter().map(String::capacity).sum::<usize>()
            + id.len();
        if cost <= BODY_CACHE_BYTES - self.bytes {
            self.bytes += cost;
            self.lines.insert(id.to_owned(), lines);
        }
        excerpt
    }
}

fn find_excerpt(lines: &[String], query: &str, lower: &str) -> Option<String> {
    lines.iter().find_map(|line| {
        if let Some(first) = first_match_byte_range(line, query).first() {
            return Some(slice_context(line, first.start, first.end));
        }
        // String lowercasing also handles contextual forms such as Greek final sigma.
        line.to_lowercase()
            .contains(lower)
            .then(|| slice_context(line, 0, line.len().min(60)))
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
        dialog.search.query.clone_from(&query);
        let store = self.services.sessions.clone();
        let runtime = self.services.runtime.clone();
        cx.spawn_in(window, async move |view, cx| {
            for (index, batch) in ids.chunks(SEARCH_READ_BATCH).enumerate() {
                let batch = batch.to_vec();
                let store = store.clone();
                let needle = query.clone();
                let (returned, hits) = runtime
                    .spawn_blocking(move || {
                        let lower = needle.to_lowercase();
                        let mut hits = Vec::new();
                        for id in batch {
                            if let Some(excerpt) = cache.search(&id, &needle, &lower, || {
                                store
                                    .load_for_search(&id)
                                    .map(|file| extract_session_texts(&file))
                                    .unwrap_or_default()
                            }) {
                                hits.push((id, excerpt));
                            }
                        }
                        (cache, hits)
                    })
                    .await
                    .unwrap_or_default();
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
                            dialog.search.excerpts.extend(hits);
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
}

impl Dialog {
    pub(super) fn render_search_dialog(
        &self,
        workspace: &Workspace,
        open: bool,
        window: &Window,
        cx: &Context<Workspace>,
    ) -> AnyElement {
        let Some(entry) = &self.entry else {
            return div().into_any_element();
        };
        let palette = &workspace.palette;
        let scheme = workspace.scheme;
        let query = entry.read(cx).value().to_string();
        let results = self.search_results(workspace, &query);
        let selected = self.search.active_index(&results, &query);
        let count = results.len();
        let limit = self.search.limit;
        let reading = self.search.reading && !query.trim().is_empty();
        let list_max_height =
            px(368.).min((window.viewport_size().height * 0.88 - px(152.)).max(px(0.)));
        let scroll = self.search.scroll.clone();
        let viewport = scroll.clone();
        let search_id = entry.entity_id();
        let workspace_entity = cx.weak_entity();
        let hover = hover_bg(palette);

        let rows = results
            .into_iter()
            .take(limit)
            .enumerate()
            .map(|(index, hit)| {
                let id = hit.session.id.clone();
                let color = mode_palette(hit.session.mode, scheme);
                let busy = workspace.jobs.contains_key(&id);
                let active_row = Some(index) == selected;
                let title_ranges = match_byte_ranges(&hit.session.title, &query);

                let title_el: AnyElement = if title_ranges.is_empty() {
                    div()
                        .truncate()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(SharedString::from(hit.session.title.clone()))
                        .into_any_element()
                } else {
                    div()
                        .truncate()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(highlight_band_text(
                            hit.session.title.clone(),
                            Vec::new(),
                            title_ranges,
                            palette,
                            scheme,
                        ))
                        .into_any_element()
                };

                let mut row_content = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(0.))
                    .child(title_el);
                if let Some(excerpt) = hit.excerpt {
                    let excerpt_ranges = match_byte_ranges(excerpt, &query);
                    let excerpt = SharedString::from(excerpt.to_owned());
                    let snippet_el: AnyElement = if excerpt_ranges.is_empty() {
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(palette.muted_foreground.rgb()))
                            .child(excerpt)
                            .into_any_element()
                    } else {
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(palette.muted_foreground.rgb()))
                            .child(highlight_band_text(
                                excerpt,
                                Vec::new(),
                                excerpt_ranges,
                                palette,
                                scheme,
                            ))
                            .into_any_element()
                    };
                    row_content = row_content.child(snippet_el);
                }

                div()
                    .id(SharedString::from(format!("search-hit-{id}")))
                    .test_support()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(6.))
                    .min_h(px(36.))
                    .rounded(px(12.))
                    .cursor_pointer()
                    .role(gpui_kit::Role::ListBoxOption)
                    .aria_selected(active_row)
                    .when(active_row, |row| row.bg(rgb(palette.accent.rgb())))
                    .when(!active_row, |row| row.hover(move |s| s.bg(hover)))
                    .child(div().flex_shrink_0().child(if busy {
                        spinning_svg("circle-notch", 16.0, 900, rgb(color.primary.rgb()).into())
                            .into_any_element()
                    } else {
                        div()
                            .text_color(rgb(color.primary.rgb()))
                            .child(icon(mode_icon(hit.session.mode), 16.))
                            .into_any_element()
                    }))
                    .child(row_content)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick_session(id.clone(), window, cx);
                    }))
            });

        let panel = div()
            .flex()
            .flex_col()
            .w_full()
            .max_h(px(460.))
            .capture_key_down(cx.listener(move |this, key: &KeyDownEvent, window, cx| {
                let key = key.keystroke.key.as_str();
                if !matches!(key, "up" | "down" | "enter") {
                    return;
                }
                let Some(dialog) = this.dialog.as_ref() else {
                    return;
                };
                let Some(entry) = dialog
                    .entry
                    .as_ref()
                    .filter(|entry| !entry.read(cx).is_composing())
                else {
                    return;
                };
                let query = entry.read(cx).value();
                let results = dialog.search_results(this, &query);
                if key == "enter" {
                    if let Some(index) = dialog.search.active_index(&results, &query) {
                        this.pick_session(results[index].session.id.clone(), window, cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                let step = if key == "up" { -1isize } else { 1 };
                if results.is_empty() {
                    return;
                }
                let index = match dialog.search.active_index(&results, &query) {
                    Some(current) => {
                        (current as isize + step).rem_euclid(results.len() as isize) as usize
                    }
                    None if step < 0 => results.len() - 1,
                    None => 0,
                };
                let id = results[index].session.id.clone();
                if let Some(dialog) = &mut this.dialog {
                    dialog.search.selected = Some(id);
                    let required = (index / SEARCH_RESULT_PAGE + 1) * SEARCH_RESULT_PAGE;
                    dialog.search.limit = dialog.search.limit.max(required);
                    scroll_to_smooth_item(&dialog.search.scroll, index);
                }
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(56.))
                    .flex_shrink_0()
                    .px(px(20.))
                    .border_b_1()
                    .border_color(rgba_alpha(palette.border, 0.6))
                    .child(
                        div()
                            .text_color(rgb(palette.muted_foreground.rgb()))
                            .child(icon(I::MagnifyingGlass, 17.)),
                    )
                    .child(div().flex_1().min_w_0().child(Input::new(entry))),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.))
                    .max_h(list_max_height)
                    .child(
                        div()
                            .id("search-results")
                            .role(gpui_kit::Role::ListBox)
                            .aria_label(ui_text!("search.results"))
                            .test_support()
                            .w_full()
                            .max_h(list_max_height)
                            .overflow_y_scroll()
                            .smooth_scroll(&scroll)
                            .p(px(8.))
                            .when(count > 9, |list| list.pr(px(16.)))
                            .on_mouse_move(cx.listener(|this, _, _, cx| {
                                if let Some(dialog) = &mut this.dialog
                                    && dialog.search.selected.take().is_some()
                                {
                                    cx.notify();
                                }
                            }))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .when(count == 0 && !reading, |list| {
                                list.child(
                                    div()
                                        .px(px(12.))
                                        .py(px(24.))
                                        .text_center()
                                        .text_size(px(14.))
                                        .text_color(rgb(palette.muted_foreground.rgb()))
                                        .child(if workspace.sessions.is_empty() {
                                            ui_text!("common.history_empty")
                                        } else {
                                            ui_text!("common.no_results")
                                        }),
                                )
                            })
                            .children(rows)
                            .when(limit < count, |list| {
                                list.child(
                                    canvas(
                                        move |bounds, window, cx| {
                                            if bounds.top() <= viewport.bounds().bottom() {
                                                window.defer(cx, move |_, cx| {
                                                    let _ =
                                                        workspace_entity.update(cx, |this, cx| {
                                                            if let Some(dialog) = &mut this.dialog
                                                                && dialog
                                                                    .entry
                                                                    .as_ref()
                                                                    .is_some_and(|entry| {
                                                                        entry.entity_id()
                                                                            == search_id
                                                                    })
                                                                && dialog.search.limit == limit
                                                            {
                                                                dialog.search.limit +=
                                                                    SEARCH_RESULT_PAGE;
                                                                cx.notify();
                                                            }
                                                        });
                                                });
                                            }
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .h(px(1.)),
                                )
                            })
                            .when(reading, |list| {
                                list.child(
                                    div()
                                        .py(px(8.))
                                        .text_center()
                                        .text_size(px(12.))
                                        .text_color(rgb(palette.muted_foreground.rgb()))
                                        .child(ui_text!("search.reading_messages")),
                                )
                            }),
                    )
                    .child(Scrollbar::vertical(&scroll)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgba_alpha(palette.border, 0.50))
                    .px(px(20.))
                    .py(px(10.))
                    .text_size(px(12.))
                    .text_color(rgb(palette.muted_foreground.rgb()))
                    .child(if query.trim().is_empty() {
                        ui_fmt!("search.history_count", count = count)
                    } else {
                        ui_fmt!("search.result_count", count = count)
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(shortcut_badge(&["↑"], false, palette))
                                    .child(shortcut_badge(&["↓"], false, palette))
                                    .child(ui_text!("search.navigate")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(shortcut_badge(&["Enter"], false, palette))
                                    .child(ui_text!("common.open")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(shortcut_badge(&["Esc"], false, palette))
                                    .child(ui_text!("common.close")),
                            ),
                    ),
            );

        mumo_dialog(
            "search-modal",
            open,
            DialogSize::Command,
            palette,
            scheme,
            panel,
        )
        .on_dismiss(cx.listener(|this, _, window, cx| this.cancel_dialog(window, cx)))
        .into_any_element()
    }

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
                })
                .collect();
        }
        let lower_needle = needle.to_lowercase();
        let mut results = Vec::new();
        for session in &workspace.sessions {
            let in_title = !first_match_byte_range(&session.title, needle).is_empty()
                || session.title.to_lowercase().contains(&lower_needle);
            if in_title {
                results.push(SearchHit {
                    session,
                    excerpt: None,
                });
                continue;
            }
            if self.search.query == needle
                && let Some(excerpt) = self.search.excerpts.get(&session.id)
            {
                results.push(SearchHit {
                    session,
                    excerpt: Some(excerpt),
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

pub(super) fn extract_session_texts(file: &SessionFile) -> Vec<String> {
    let mut out = Vec::new();
    for msg in &file.messages {
        match msg {
            ChatMessage::User {
                text, attachment, ..
            } => {
                if !text.trim().is_empty() {
                    out.push(text.clone());
                } else if let Some(name) = attachment.as_ref().and_then(|a| a["name"].as_str())
                    && !name.trim().is_empty()
                {
                    out.push(name.to_owned());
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
                    out.push(joined);
                }
            }
            ChatMessage::Assistant { reply: None, .. } => {}
        }
    }
    for line in &mut out {
        if !line.contains(char::is_whitespace) {
            continue;
        }
        let mut normalized = String::with_capacity(line.len());
        for word in line.split_whitespace() {
            if !normalized.is_empty() {
                normalized.push(' ');
            }
            normalized.push_str(word);
        }
        *line = normalized;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_invalidate_pending_batches_even_when_the_query_is_retyped() {
        let mut state = SearchState {
            query: "test".into(),
            ..Default::default()
        };
        state.excerpts.insert("a".into(), "test".into());
        state.reset_results();
        assert!(state.excerpts.is_empty());
        assert_ne!(state.query, "test");
    }

    #[test]
    fn repeated_queries_reuse_text_and_oversized_entries_still_match() {
        let mut cache = BodyCache::default();
        let text = cache.search("1", "猫", "猫", || vec!["犬と猫".into()]);
        assert_eq!(text.as_deref(), Some("犬と猫"));
        assert!(
            cache
                .search("1", "鳥", "鳥", || panic!("reloaded"))
                .is_none()
        );
        let hit = cache.search("2", "a", "a", || vec!["a".repeat(BODY_CACHE_BYTES)]);
        assert_eq!(hit, Some(format!("{}…", "a".repeat(61))));
        assert!(!cache.lines.contains_key("2"));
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
