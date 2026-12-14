use super::*;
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
        let results = self.search_results(workspace, &query);
        let selected = self.search.active_index(&results, &query);
        let count = results.len();
        let limit = self.search.limit;
        let reading = self.search.reading && !query.trim().is_empty();
        let failed_count = if self.search.query == query.trim() {
            self.search.failed_count
        } else {
            0
        };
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
                let target_message_id = hit.message_id.map(str::to_owned);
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
                        this.pick_session_at_message(
                            id.clone(),
                            target_message_id.clone(),
                            window,
                            cx,
                        );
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
                                let empty = search_empty_state(
                                    workspace.sessions.is_empty(),
                                    failed_count,
                                    &query,
                                );
                                let color = match empty {
                                    SearchEmptyState::ReadFailed => rgb(palette.destructive.rgb()),
                                    SearchEmptyState::HistoryEmpty
                                    | SearchEmptyState::NoResults => {
                                        rgb(palette.muted_foreground.rgb())
                                    }
                                };
                                let message = match empty {
                                    SearchEmptyState::HistoryEmpty => {
                                        ui_text!("common.history_empty")
                                    }
                                    SearchEmptyState::ReadFailed => {
                                        ui_text!("search.load_failed")
                                    }
                                    SearchEmptyState::NoResults => {
                                        ui_text!("common.no_results")
                                    }
                                };
                                list.child(
                                    div()
                                        .px(px(12.))
                                        .py(px(24.))
                                        .text_center()
                                        .text_size(px(14.))
                                        .text_color(color)
                                        .child(message),
                                )
                            })
                            .children(rows)
                            .when(count > 0 && failed_count > 0 && !reading, |list| {
                                list.child(
                                    div()
                                        .px(px(12.))
                                        .py(px(8.))
                                        .text_center()
                                        .text_size(px(12.))
                                        .text_color(rgb(palette.status.warn.color.rgb()))
                                        .child(ui_fmt!("search.load_error", count = failed_count)),
                                )
                            })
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
}
