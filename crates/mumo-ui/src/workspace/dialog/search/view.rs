use super::*;
use crate::typography::{TextRole, TextRoleExt};
use gpui_kit::{Div, EntityId, Pixels, WeakEntity};
use mumo_core::theme::ThemePalette;

const MIN_SCROLLBAR_ROWS: usize = 10;

impl Dialog {
    pub(in super::super) fn render_search_dialog(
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
        let list_max_height =
            px(368.).min((window.viewport_size().height * 0.88 - px(152.)).max(px(0.)));
        let search_id = entry.entity_id();

        let (results_panel, count) =
            self.render_search_results(workspace, &query, search_id, list_max_height, cx);

        let panel = div()
            .flex()
            .flex_col()
            .w_full()
            .max_h(px(460.))
            .capture_key_down(cx.listener(handle_search_key_down))
            .child(self.render_search_header(palette))
            .child(results_panel)
            .child(render_search_footer(&query, count, palette));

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

    fn render_search_header(&self, palette: &ThemePalette) -> Div {
        let mut header = div()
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
            );
        if let Some(entry) = &self.entry {
            header = header.child(div().flex_1().min_w_0().child(Input::new(entry)));
        }
        header
    }

    fn render_search_results(
        &self,
        workspace: &Workspace,
        query: &str,
        search_id: EntityId,
        list_max_height: Pixels,
        cx: &Context<Workspace>,
    ) -> (Div, usize) {
        let palette = &workspace.palette;
        let scheme = workspace.scheme;
        let results = self.search_results(workspace, query);
        let selected = self.search.active_index(&results, query);
        let count = results.len();
        let limit = self.search.limit;
        let reading = self.search.reading && !query.trim().is_empty();
        let failed_count = if self.search.query == query.trim() {
            self.search.failed_count
        } else {
            0
        };
        let scroll = self.search.scroll.clone();
        let viewport = scroll.clone();
        let workspace_entity = cx.weak_entity();
        let hover = hover_bg(palette);

        let rows = results
            .into_iter()
            .take(limit)
            .enumerate()
            .map(|(index, hit)| {
                let id = hit.session.id.clone();
                let target_message_id = hit.message_id.map(str::to_owned);
                let color = mode_palette(hit.session.mode, scheme);
                let busy = workspace.jobs.contains_key(&id);
                let active_row = Some(index) == selected;
                let title_ranges = match_byte_ranges(&hit.session.title, query);

                let title_el: AnyElement = if title_ranges.is_empty() {
                    div()
                        .text_role(TextRole::InteractiveItem)
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(SharedString::from(hit.session.title.clone()))
                        .into_any_element()
                } else {
                    div()
                        .text_role(TextRole::InteractiveItem)
                        .truncate()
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
                    let excerpt_ranges = match_byte_ranges(excerpt, query);
                    let excerpt = SharedString::from(excerpt.to_owned());
                    let snippet_el: AnyElement = if excerpt_ranges.is_empty() {
                        div()
                            .text_role(TextRole::Label)
                            .truncate()
                            .text_color(rgb(palette.muted_foreground.rgb()))
                            .child(excerpt)
                            .into_any_element()
                    } else {
                        div()
                            .text_role(TextRole::Label)
                            .truncate()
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
                        this.pick_session_at_message(
                            id.clone(),
                            target_message_id.clone(),
                            window,
                            cx,
                        );
                    }))
            });

        let list = div()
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
                    .when(count >= MIN_SCROLLBAR_ROWS, |list| list.pr(px(16.)))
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
                        list.child(render_empty_state(
                            workspace.sessions.is_empty(),
                            failed_count,
                            query,
                            palette,
                        ))
                    })
                    .children(rows)
                    .when(count > 0 && failed_count > 0 && !reading, |list| {
                        list.child(
                            div()
                                .text_role(TextRole::Helper)
                                .px(px(12.))
                                .py(px(8.))
                                .text_center()
                                .text_color(rgb(palette.status.warn.color.rgb()))
                                .child(ui_fmt!("search.load_error", count = failed_count)),
                        )
                    })
                    .when(limit < count, |list| {
                        list.child(Self::render_infinite_scroll_sentinel(
                            viewport,
                            workspace_entity,
                            search_id,
                            limit,
                        ))
                    })
                    .when(reading, |list| {
                        list.child(
                            div()
                                .text_role(TextRole::Helper)
                                .py(px(8.))
                                .text_center()
                                .text_color(rgb(palette.muted_foreground.rgb()))
                                .child(ui_text!("search.reading_messages")),
                        )
                    }),
            )
            .child(Scrollbar::vertical(&scroll));

        (list, count)
    }

    fn render_infinite_scroll_sentinel(
        viewport: ScrollHandle,
        workspace_entity: WeakEntity<Workspace>,
        search_id: EntityId,
        limit: usize,
    ) -> AnyElement {
        canvas(
            move |bounds, window, cx| {
                if bounds.top() <= viewport.bounds().bottom() {
                    window.defer(cx, move |_, cx| {
                        let _ = workspace_entity.update(cx, |this, cx| {
                            if let Some(dialog) = &mut this.dialog
                                && dialog
                                    .entry
                                    .as_ref()
                                    .is_some_and(|entry| entry.entity_id() == search_id)
                                && dialog.search.limit == limit
                            {
                                dialog.search.limit += SEARCH_RESULT_PAGE;
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .h(px(1.))
        .into_any_element()
    }
}

fn handle_search_key_down(
    this: &mut Workspace,
    key: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let key = key.keystroke.key.as_str();
    if key == "escape"
        && this
            .dialog
            .as_ref()
            .and_then(|dialog| dialog.entry.as_ref())
            .is_some_and(|input| input.read(cx).is_composing())
    {
        cx.stop_propagation();
        return;
    }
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
            let hit = &results[index];
            this.pick_session_at_message(
                hit.session.id.clone(),
                hit.message_id.map(str::to_owned),
                window,
                cx,
            );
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
        Some(current) => (current as isize + step).rem_euclid(results.len() as isize) as usize,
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
}

fn render_empty_state(
    history_empty: bool,
    failed_count: usize,
    query: &str,
    palette: &ThemePalette,
) -> Div {
    let empty = search_empty_state(history_empty, failed_count, query);
    let color = match empty {
        SearchEmptyState::ReadFailed => rgb(palette.destructive.rgb()),
        SearchEmptyState::HistoryEmpty | SearchEmptyState::NoResults => {
            rgb(palette.muted_foreground.rgb())
        }
    };
    let message = match empty {
        SearchEmptyState::HistoryEmpty => ui_text!("common.history_empty"),
        SearchEmptyState::ReadFailed => ui_text!("search.load_failed"),
        SearchEmptyState::NoResults => ui_text!("common.no_results"),
    };
    div()
        .text_role(TextRole::UiBody)
        .px(px(12.))
        .py(px(24.))
        .text_center()
        .text_color(color)
        .child(message)
}

fn render_search_footer(query: &str, count: usize, palette: &ThemePalette) -> Div {
    div()
        .text_role(TextRole::Label)
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .items_center()
        .justify_between()
        .flex_shrink_0()
        .border_t_1()
        .border_color(rgba_alpha(palette.border, 0.50))
        .px(px(20.))
        .py(px(10.))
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
                .flex_wrap()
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
        )
}
