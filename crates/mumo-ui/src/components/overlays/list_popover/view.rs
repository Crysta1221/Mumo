use super::*;
use crate::typography::{TextRole, TextRoleExt};

impl Render for ListPopoverList {
    fn render(&mut self, _: &mut Window, cx: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        let Some(palette) = self.palette else {
            return div().into_any_element();
        };
        let dark = palette.is_dark();
        let show_search = self.show_search();
        let highlighted = self.highlighted;
        let key_nav = self.key_nav_active;
        let selected_id = self.selected_id.clone();
        let hover = hover_bg(&palette);
        let border = rgba_alpha(palette.foreground, if dark { 0.10 } else { 0.05 });
        let fg: Hsla = rgb(palette.foreground.rgb()).into();
        let accent_bg: Hsla = rgb(palette.accent.rgb()).into();
        let accent_fg: Hsla = rgb(palette.accent_foreground.rgb()).into();
        let ring_color: Hsla = rgb(palette.ring.rgb()).into();
        let scroll = self.scroll.clone();
        let scope = cx.entity_id();

        let max_list_h = self.fixed_list_height.unwrap_or(LIST_HEIGHT).min(
            self.available_height.map_or(f32::INFINITY, |height| {
                (f32::from(height) - self.chrome_height()).max(ROW_HEIGHT)
            }),
        );
        let has_overflow = self.visible.height > max_list_h;
        let mut rows = div()
            .id(SharedString::from(format!("list-popover-scroll-{scope:?}")))
            .role(gpui_kit::Role::ListBox)
            .max_h(px(max_list_h))
            .when(self.fixed_list_height.is_some(), |list| {
                list.h(px(max_list_h))
            })
            .overflow_y_scroll()
            .smooth_scroll(&scroll)
            .flex()
            .flex_col()
            .when(has_overflow, |list| list.pr(px(10.)))
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                if this.key_nav_active {
                    this.key_nav_active = false;
                    cx.notify();
                }
            }));

        if self.visible.rows.is_empty() {
            let empty_msg = if self.items.is_empty() {
                self.empty_label.clone()
            } else {
                SharedString::from(ui_text!("common.no_results"))
            };
            rows = rows.child(
                div()
                    .px(px(12.))
                    .py(px(16.))
                    .text_center()
                    .text_role(TextRole::UiBody)
                    .text_color(rgb(palette.muted_foreground.rgb()))
                    .child(empty_msg),
            );
        } else {
            let items = self.items.clone();
            let visible = self.visible.clone();
            let view = cx.entity().downgrade();
            let height = px(visible.height);
            rows = rows.child(
                canvas(
                    move |bounds, window, cx| {
                        let clip = window.content_mask().bounds;
                        let top = f32::from(clip.top() - bounds.top());
                        let bottom = f32::from(clip.bottom() - bounds.top());
                        let first = visible.rows.partition_point(|row| row.bottom() <= top);
                        let end = visible.rows.partition_point(|row| row.top < bottom);
                        let mut mounted = Vec::with_capacity(end.saturating_sub(first));
                        for index in first..end {
                            let row = &visible.rows[index];
                            let item = &items[row.index];
                            let id = item.id.clone();
                            let is_selected = selected_id.as_deref() == Some(id.as_str());
                            let is_key_row = key_nav && index == highlighted;
                            let view = view.clone();
                            let mut element = div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .when(row.header > 0., |col| {
                                    col.child(
                                        div()
                                            .h(px(row.header))
                                            .flex_shrink_0()
                                            .px(px(12.))
                                            .pt(px(row.header - 18.))
                                            .text_role(TextRole::Label)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(palette.muted_foreground.rgb()))
                                            .child(item.group.clone().unwrap_or_default()),
                                    )
                                })
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "popover-item-{scope:?}-{index}-{}",
                                            item.id
                                        )))
                                        .role(gpui_kit::Role::ListBoxOption)
                                        .aria_label(SharedString::from(item.label.clone()))
                                        .aria_selected(is_selected)
                                        .relative()
                                        .flex()
                                        .flex_shrink_0()
                                        .items_center()
                                        .gap(px(10.))
                                        .h(px(ROW_HEIGHT))
                                        .px(px(14.))
                                        .rounded_full()
                                        .cursor_pointer()
                                        .text_role(TextRole::Control)
                                        .when(is_selected, |row| {
                                            row.bg(accent_bg)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(accent_fg)
                                        })
                                        .when(!is_selected, |row| {
                                            row.text_color(rgb(palette.popover_foreground.rgb()))
                                                .hover(move |s| s.bg(hover).text_color(fg))
                                        })
                                        .when(is_key_row, |row| {
                                            row.child(
                                                div()
                                                    .absolute()
                                                    .inset_0()
                                                    .rounded_full()
                                                    .border_2()
                                                    .border_color(ring_color),
                                            )
                                            .when(!is_selected, |r| r.bg(hover))
                                        })
                                        .when_some(
                                            render_leading(item.leading.as_ref(), &palette),
                                            |row, lead| row.child(lead),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .child(SharedString::from(item.label.clone())),
                                        )
                                        .when_some(item.trailing_badge.as_ref(), |row, badge| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .rounded_full()
                                                    .px(px(7.))
                                                    .py(px(1.))
                                                    .bg(rgb(palette.muted.rgb()))
                                                    .text_role(TextRole::CompactBadge)
                                                    .text_color(rgb(palette.muted_foreground.rgb()))
                                                    .child(SharedString::from(badge.clone())),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .opacity(if is_selected { 1. } else { 0. })
                                                .text_color(rgb(palette.primary.rgb()))
                                                .child(icon(I::Check, 16.)),
                                        )
                                        .on_click(move |_, window, cx| {
                                            let _ = view.update(cx, |this, cx| {
                                                this.pick(id.clone(), window, cx)
                                            });
                                        }),
                                )
                                .into_any_element();
                            element.prepaint_as_root(
                                point(bounds.left(), bounds.top() + px(row.top)),
                                size(
                                    AvailableSpace::Definite(bounds.size.width),
                                    AvailableSpace::Definite(px(row.bottom() - row.top)),
                                ),
                                window,
                                cx,
                            );
                            mounted.push(element);
                        }
                        mounted
                    },
                    |_, mounted, window, cx| {
                        for mut element in mounted {
                            element.paint(window, cx);
                        }
                    },
                )
                .w_full()
                .h(height)
                .flex_shrink_0(),
            );
        }

        let mut scroll_container = div().relative().max_h(px(max_list_h));
        if self.fixed_list_height.is_some() {
            scroll_container = scroll_container.h(px(max_list_h));
        }

        div()
            .id(SharedString::from(format!(
                "list-popover-surface-{scope:?}"
            )))
            .when(!show_search, |surface| {
                surface.track_focus(&self.list_focus)
            })
            .flex()
            .flex_col()
            .w(px(self.width))
            .p(px(6.))
            .rounded(px(22.))
            .bg(rgb(palette.popover.rgb()))
            .border_1()
            .border_color(border)
            .shadow_lg()
            .overflow_hidden()
            .capture_key_down(cx.listener(move |list, key: &KeyDownEvent, window, cx| {
                let count = list.visible.rows.len() + usize::from(list.footer_label.is_some());
                if count == 0 || (show_search && list.search.read(cx).is_composing()) {
                    return;
                }
                let from = if list.key_nav_active {
                    Some(list.highlighted)
                } else {
                    list.selected_row()
                };
                let highlighted = match key.keystroke.key.as_str() {
                    "up" => from
                        .and_then(|index| index.checked_sub(1))
                        .unwrap_or(count - 1),
                    "down" => from.map_or(0, |index| (index + 1) % count),
                    "enter"
                        if list.key_nav_active
                            && list.highlighted == list.visible.rows.len()
                            && list.footer_label.is_some() =>
                    {
                        list.trigger_footer(window, cx);
                        window.prevent_default();
                        cx.stop_propagation();
                        return;
                    }
                    "enter" if !show_search && list.key_nav_active => {
                        if let Some(id) = list.highlighted_item().map(|item| item.id.clone()) {
                            list.pick(id, window, cx);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                        return;
                    }
                    _ => return,
                };
                list.highlighted = highlighted;
                list.scroll_to_highlight();
                list.key_nav_active = true;
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
            .when(show_search, |root| {
                root.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(43.))
                        .mb(px(4.))
                        .px(px(12.))
                        .pt(px(2.))
                        .pb(px(8.))
                        .border_b_1()
                        .border_color(rgba_alpha(palette.border, 0.60))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(palette.muted_foreground.rgb()))
                                .child(icon(I::MagnifyingGlass, 16.)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_role(TextRole::UiBody)
                                .child(Input::new(&self.search)),
                        ),
                )
            })
            .child(scroll_container.child(rows).when(has_overflow, |list| {
                list.child(Scrollbar::vertical(&scroll))
            }))
            .when_some(self.footer_label.clone(), |root, footer| {
                let footer_icon = self.footer_icon;
                let focused = self.key_nav_active && self.highlighted == self.visible.rows.len();
                root.child(
                    div()
                        .mt(px(4.))
                        .pt(px(4.))
                        .border_t_1()
                        .border_color(rgba_alpha(palette.border, 0.60))
                        .child(
                            div()
                                .id(SharedString::from(format!("list-popover-footer-{scope:?}")))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .h(px(ROW_HEIGHT))
                                .px(px(14.))
                                .rounded_full()
                                .cursor_pointer()
                                .text_role(TextRole::Control)
                                .text_color(rgb(palette.muted_foreground.rgb()))
                                .hover(move |s| s.bg(hover).text_color(fg))
                                .when(focused, |s| s.bg(hover).text_color(fg))
                                .when_some(footer_icon, |row, glyph| {
                                    row.child(div().flex_shrink_0().child(icon(glyph, 16.)))
                                })
                                .role(gpui_kit::Role::Button)
                                .aria_label(SharedString::from(footer.clone()))
                                .child(SharedString::from(footer))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.trigger_footer(window, cx);
                                })),
                        ),
                )
            })
            .into_any_element()
    }
}
