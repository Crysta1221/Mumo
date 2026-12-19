mod session;

use crate::components::button::ButtonLabelExt as _;
use crate::components::input::InputLabelExt as _;
use jiff::{Timestamp, ZonedDateTime, civil::Date, tz::TimeZone};

use crate::components::MumoPopover;
use crate::components::SmoothScrollExt;

use super::{HISTORY_PAGE_SIZE, SIDEBAR_BREAKPOINT, SIDEBAR_DURATION, Workspace, dialog};
use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon, icon_weighted, spinning_svg},
    components::{ButtonSize, ButtonVariant, mumo_button},
    composer::mode_icon,
    motion::{EASE, EASE_SETTLE, entrance, hover_bg, rgba_alpha},
    settings::SettingsSection,
    typography::{TextRole, TextRoleExt},
};
use gpui_kit::{
    Anchor, AnyElement, AppContext as _, Context, Div, Entity, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Window,
    base::{
        Button, Scrollbar,
        input::{Input, InputEvent, InputState},
    },
    div, hsla,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    storage::{Mode, Session},
    theme::mode_palette,
};
use std::time::{Duration, Instant};

pub(super) struct HistoryRename {
    pub(super) id: String,
    pub(super) input: Entity<InputState>,
    pub(super) restore: FocusHandle,
    _events: Subscription,
}

impl Workspace {
    pub(super) fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.viewport_size().width < px(SIDEBAR_BREAKPOINT) {
            if self.sidebar_sheet_open {
                self.close_sidebar_sheet(window, cx);
            } else {
                self.sidebar_sheet_open = true;
                self.sidebar_sheet_restore = window.focused(cx);
                self.sidebar_sheet_primary.focus(window, cx);
                cx.notify();
            }
            return;
        }
        self.sidebar_open = !self.sidebar_open;
        self.sidebar_motion.retarget(
            [if self.sidebar_open { 1.0 } else { 0.0 }],
            Instant::now(),
            SIDEBAR_DURATION,
            EASE_SETTLE,
        );
        cx.notify();
    }

    pub(super) fn close_sidebar_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.sidebar_sheet_open) {
            if let Some(focus) = self.sidebar_sheet_restore.take() {
                focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn sidebar(
        &self,
        width: f32,
        narrow: bool,
        has_bg: bool,
        (label_opacity, history_opacity): (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let palette = &self.palette;
        let scroll = self.sidebar_scroll.clone();
        let bg = if has_bg && !narrow {
            hsla(0.0, 0.0, 0.0, 0.0)
        } else {
            rgb(palette.sidebar.rgb()).into()
        };
        let action = |id, glyph, label, variant| {
            mumo_button(id, variant, ButtonSize::Default, palette)
                .justify_start()
                .w_full()
                .h(px(36.))
                .px(px(12.))
                .gap(px(8.))
                .overflow_hidden()
                .accessibility_label(label)
                .child(icon(glyph, 16.))
                .child(
                    div()
                        .whitespace_nowrap()
                        .opacity(label_opacity)
                        .child(label),
                )
        };

        let header = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .px(px(8.))
            .pt(px(14.))
            .pb(px(8.))
            .child(
                action(
                    "new-session",
                    I::NotePencil,
                    new_session_label(self.mode),
                    ButtonVariant::Default,
                )
                .when(narrow, |button| {
                    button.track_focus(&self.sidebar_sheet_primary)
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if narrow {
                        this.close_sidebar_sheet(window, cx);
                    }
                    this.new_session(window, cx);
                })),
            )
            .child(
                action(
                    "find-session",
                    I::MagnifyingGlass,
                    ui_text!("search.query"),
                    ButtonVariant::Ghost,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if narrow {
                        this.close_sidebar_sheet(window, cx);
                    }
                    this.open_dialog(dialog::Page::Search, window, cx);
                })),
            );

        let footer = action(
            "settings-sidebar",
            I::Gear,
            ui_text!("common.settings"),
            ButtonVariant::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            if narrow {
                this.close_sidebar_sheet(window, cx);
            }
            this.open_settings(SettingsSection::General, window, cx);
        }));

        let root = div()
            .flex()
            .flex_col()
            .w(px(width))
            .h_full()
            .bg(bg)
            .text_color(rgb(palette.sidebar_foreground.rgb()))
            .child(header);
        let tz = TimeZone::system();
        let today = ZonedDateTime::now().date();
        let mut groups: Vec<AnyElement> = Vec::new();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut group_label: Option<String> = None;
        for (index, session) in self.sessions.iter().take(self.history_limit).enumerate() {
            let label = Timestamp::from_millisecond(session.updated_at)
                .ok()
                .map(|updated| day_label(today, updated.to_zoned_datetime(tz.clone()).date()))
                .unwrap_or_else(|| ui_text!("workspace.history.day_group.older").into());
            if group_label.as_ref() != Some(&label)
                && let Some(previous) = group_label.replace(label)
            {
                groups.push(history_group(previous, std::mem::take(&mut rows), palette));
            }
            let (start, delay, focus) = window
                .use_keyed_state(
                    SharedString::from(format!("history-row-state-{}-{narrow}", session.id)),
                    cx,
                    |_, cx| {
                        (
                            Instant::now(),
                            Duration::from_millis((index % 30).min(10) as u64 * 18),
                            cx.focus_handle(),
                        )
                    },
                )
                .read(cx)
                .clone();
            let progress = if history_opacity > 0.0 {
                entrance(
                    Some(start),
                    Instant::now(),
                    delay,
                    Duration::from_millis(200),
                    EASE,
                    window,
                    cx,
                )
            } else {
                1.0
            };
            rows.push(
                div()
                    .relative()
                    .left(px(-4.0 * (1.0 - progress)))
                    .opacity(progress)
                    .child(self.history_row(session, narrow, &focus, cx))
                    .into_any_element(),
            );
        }

        if let Some(label) = group_label {
            groups.push(history_group(label, rows, palette));
        }

        root.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .opacity(history_opacity)
                .when(history_opacity == 0.0, |view| view.invisible())
                .child(
                    div()
                        .id("sidebar-history")
                        .overflow_y_scroll()
                        .size_full()
                        .smooth_scroll(&scroll)
                        .flex()
                        .flex_col()
                        .children(groups)
                        .when(self.history_loaded && self.sessions.is_empty(), |list| {
                            list.child(
                                div()
                                    .text_role(TextRole::UiBody)
                                    .px(px(20.))
                                    .py(px(12.))
                                    .text_color(rgb(palette.muted_foreground.rgb()))
                                    .child(ui_text!("common.history_empty")),
                            )
                        })
                        .when(
                            history_opacity > 0.0 && self.sessions.len() > self.history_limit,
                            |list| {
                                let limit = self.history_limit;
                                let viewport = scroll.clone();
                                let workspace = cx.weak_entity();
                                list.child(
                                    gpui_kit::canvas(
                                        move |bounds, window, cx| {
                                            if bounds.origin.y
                                                <= viewport.bounds().bottom() + px(48.)
                                            {
                                                let workspace = workspace.clone();
                                                window.defer(cx, move |_, cx| {
                                                    let _ = workspace.update(cx, |this, cx| {
                                                        if this.history_limit == limit {
                                                            this.history_limit += HISTORY_PAGE_SIZE;
                                                            cx.notify();
                                                        }
                                                    });
                                                });
                                            }
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .h(px(1.))
                                    .flex_shrink_0(),
                                )
                            },
                        ),
                )
                .child(Scrollbar::vertical(&scroll)),
        )
        .child(div().p(px(8.)).child(footer))
    }

    fn start_history_rename(
        &mut self,
        id: String,
        title: String,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .input_label(ui_text!("workspace.history.actions.name"))
                .default_value(title)
        });
        let events = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if !this
                .history_rename
                .as_ref()
                .is_some_and(|current| current.input == *input)
            {
                return;
            }
            match event {
                InputEvent::PressEnter { .. } if !input.read(cx).is_composing() => {
                    this.finish_history_rename(true, true, window, cx);
                }
                InputEvent::Blur => this.finish_history_rename(true, false, window, cx),
                _ => {}
            }
        });
        self.history_rename = Some(HistoryRename {
            id,
            input: input.clone(),
            restore,
            _events: events,
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    pub(super) fn finish_history_rename(
        &mut self,
        save: bool,
        restore: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(rename) = self.history_rename.take() {
            if save {
                self.rename_session(
                    rename.id,
                    rename.input.read(cx).value().to_string(),
                    window,
                    cx,
                );
            }
            if restore {
                rename.restore.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn history_row(
        &self,
        session: &Session,
        narrow: bool,
        focus: &FocusHandle,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = session.id.clone();
        let active = self
            .session
            .as_ref()
            .is_some_and(|file| file.id == session.id);
        let updating = self.jobs.contains_key(&session.id);
        let color = mode_palette(session.mode, self.scheme);
        let hover = hover_bg(&self.palette);

        let leading: AnyElement = if updating {
            spinning_svg("circle-notch", 15.0, 1000, rgb(color.primary.rgb()).into())
                .into_any_element()
        } else {
            div()
                .text_color(rgb(color.primary.rgb()))
                .child(icon(mode_icon(session.mode), 16.))
                .into_any_element()
        };

        let palette = self.palette;
        if let Some(rename) = self
            .history_rename
            .as_ref()
            .filter(|rename| rename.id == id)
        {
            return div()
                .id("rename-history-inline")
                .flex()
                .items_center()
                .gap(px(8.))
                .w_full()
                .h(px(36.))
                .px(px(12.))
                .rounded_full()
                .border_2()
                .border_color(rgb(palette.sidebar_ring.rgb()))
                .bg(rgb(palette.sidebar_accent.rgb()))
                .child(leading)
                .child(div().flex_1().min_w_0().child(Input::new(&rename.input)))
                .into_any_element();
        }

        let group = SharedString::from(format!("history-row-{id}"));
        let menu_id: gpui_kit::ElementId = SharedString::from(format!("history-menu-{id}")).into();
        let menu_group = group.clone();
        let trigger_id = menu_id.clone();
        let rename_id = id.clone();
        let rename_title = session.title.clone();
        let delete_id = id.clone();
        let restore = focus.clone();
        let workspace = cx.weak_entity();
        let menu = MumoPopover::new(menu_id.clone())
            .anchor(Anchor::TopRight)
            .offset(px(4.))
            .trigger_with(move |open, _, _| {
                let hover = crate::motion::hover_strong_bg(&palette);
                mumo_button(
                    trigger_id,
                    ButtonVariant::Ghost,
                    ButtonSize::IconSm,
                    &palette,
                )
                .accessibility_label(ui_text!("workspace.history.actions.chat_action"))
                .child(icon_weighted(I::DotsThree, 16., PhosphorWeight::Bold))
                .opacity(if open { 1.0 } else { 0.0 })
                .group_hover(menu_group, |style| style.opacity(1.0))
                .focus(|style| style.opacity(1.0))
                .hover(move |style| style.bg(hover))
                .into_any_element()
            })
            .content(move |_, _window, cx| {
                let popover = cx.weak_entity();
                let rename_popover = popover.clone();
                let delete_workspace = workspace.clone();
                div()
                    .flex()
                    .flex_col()
                    .w(px(172.))
                    .p(px(4.))
                    .rounded(px(18.))
                    .border_1()
                    .border_color(rgba_alpha(palette.foreground, 0.08))
                    .bg(rgb(palette.popover.rgb()))
                    .text_color(rgb(palette.popover_foreground.rgb()))
                    .shadow_lg()
                    .child(
                        mumo_button(
                            "rename-history",
                            ButtonVariant::Ghost,
                            ButtonSize::Default,
                            &palette,
                        )
                        .justify_start()
                        .w_full()
                        .gap(px(10.))
                        .disabled(updating)
                        .child(icon(I::PencilSimple, 16.))
                        .text_label(ui_text!("workspace.history.actions.name"))
                        .on_click(move |_, window, cx| {
                            let _ = rename_popover
                                .update(cx, |popover, cx| popover.dismiss(window, cx));
                            let _ = workspace.update(cx, |this, cx| {
                                this.start_history_rename(
                                    rename_id.clone(),
                                    rename_title.clone(),
                                    restore.clone(),
                                    window,
                                    cx,
                                );
                            });
                        }),
                    )
                    .child(
                        mumo_button(
                            "remove-history",
                            ButtonVariant::Ghost,
                            ButtonSize::Default,
                            &palette,
                        )
                        .justify_start()
                        .w_full()
                        .gap(px(10.))
                        .disabled(updating)
                        .text_color(rgb(palette.destructive.rgb()))
                        .child(icon(I::Trash, 16.))
                        .text_label(ui_text!("common.delete"))
                        .on_click(move |_, window, cx| {
                            let _ = popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                            let _ = delete_workspace.update(cx, |this, cx| {
                                if narrow {
                                    this.close_sidebar_sheet(window, cx);
                                }
                                this.open_dialog(
                                    dialog::Page::ConfirmDelete(delete_id.clone()),
                                    window,
                                    cx,
                                );
                            });
                        }),
                    )
            });

        div()
            .relative()
            .group(group)
            .flex()
            .items_center()
            .w_full()
            .min_w_0()
            .h(px(36.))
            .child(
                Button::new(SharedString::from(format!("history-{id}")))
                    .accessibility_label(session.title.clone())
                    .aria_selected(active)
                    .track_focus(focus)
                    .min_w_0()
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(12.))
                    .pr(px(40.))
                    .rounded_full()
                    .cursor_pointer()
                    .when_else(
                        active,
                        |row| {
                            row.bg(rgb(palette.accent.rgb()))
                                .text_color(rgb(palette.accent_foreground.rgb()))
                                .font_weight(FontWeight::SEMIBOLD)
                        },
                        |row| row.hover(move |style| style.bg(hover)),
                    )
                    .child(leading)
                    .child(
                        div()
                            .text_role(TextRole::InteractiveItem)
                            .id("history-title")
                            .flex_1()
                            .min_w_0()
                            .py(px(2.))
                            .truncate()
                            .child(session.title.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if narrow && this.sidebar_sheet_open {
                            this.close_sidebar_sheet(window, cx);
                        }
                        this.pick_session(id.clone(), window, cx);
                    })),
            )
            .child(div().absolute().top(px(2.)).right(px(2.)).child(menu))
            .into_any_element()
    }
}

fn history_group(
    label: String,
    rows: Vec<AnyElement>,
    palette: &mumo_core::theme::ThemePalette,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .p(px(8.))
        .child(
            div()
                .text_role(TextRole::Label)
                .h(px(32.))
                .flex()
                .items_center()
                .px(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba_alpha(palette.sidebar_foreground, 0.70))
                .child(label),
        )
        .child(div().flex().flex_col().gap(px(4.)).children(rows))
        .into_any_element()
}

fn new_session_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Translate => ui_text!("workspace.history.sidebar.translation"),
        Mode::Talk => ui_text!("workspace.history.sidebar.talk"),
        Mode::Learn => ui_text!("workspace.history.sidebar.learn"),
    }
}

fn day_label(today: Date, date: Date) -> String {
    if date == today {
        ui_text!("workspace.history.day_group.today").into()
    } else if today.yesterday().ok() == Some(date) {
        ui_text!("workspace.history.day_group.yesterday").into()
    } else {
        ui_fmt!(
            "workspace.history.day_group.date",
            year = date.year(),
            month = date.month(),
            day = date.day(),
        )
    }
}

#[cfg(test)]
mod tests;
