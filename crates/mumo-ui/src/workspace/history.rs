use chrono::{DateTime, Datelike, Local, NaiveDate};

use crate::components::MumoPopover;
use crate::components::SmoothScrollExt;

use super::{
    CHAT_PAGE_SIZE, HISTORY_PAGE_SIZE, SIDEBAR_BREAKPOINT, SIDEBAR_DURATION, Workspace, dialog,
};
use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon, icon_weighted, spinning_svg},
    components::{ButtonSize, ButtonVariant, mumo_button},
    composer::mode_icon,
    motion::{EASE, EASE_SETTLE, entrance, hover_bg, rgba_alpha},
    settings::SettingsSection,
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
    storage::{ChatMessage, Mode, Session},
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
    pub(super) fn reload_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history_request = self.history_request.wrapping_add(1);
        let request = self.history_request;
        let task = self.services.preload_history.take().unwrap_or_else(|| {
            let store = self.services.sessions.clone();
            self.services
                .runtime
                .spawn_blocking(move || store.load_index())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.history_request != request {
                    return;
                }
                match result {
                    Ok(Ok(index)) => {
                        this.sessions = index.entries;
                    }
                    Ok(Err(error)) => this.show_error(
                        ui_fmt!("workspace.history.reload_history.history_load_error",
                            error = error
                        ),
                        cx,
                    ),
                    Err(error) => this.show_error(error.to_string(), cx),
                }
                this.history_loaded = true;
                this.maybe_signal_ready(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.speech.update(cx, |s, cx| s.stop(cx));
        self.close_open_document(window, cx);
        self.session_request = self.session_request.wrapping_add(1);
        self.loading = None;
        self.chat_errors.remove(&None);
        self.session = None;
        self.session_needs_creation = false;
        self.model_override = None;
        self.quote = None;
        self.quote_origin_target = None;
        self.clear_attachment();
        self.toast = None;
        self.reset_chat_scroll();
        self.composer
            .update(cx, |composer, cx| composer.focus(window, cx));
        self.refresh_composer(window, cx);
    }

    fn reset_chat_scroll(&mut self) {
        self.chat_scroll = Default::default();
        self.chat_limit = CHAT_PAGE_SIZE;
        self.chat_extent = Default::default();
        self.chat_anchor = None;
        self.pending_scroll_message = None;
    }

    pub(super) fn pick_session(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_session_at_message(id, None, window, cx);
    }

    pub(super) fn pick_session_at_message(
        &mut self,
        id: String,
        target_message_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_dialog(window, cx);
        if self.session.as_ref().is_some_and(|file| file.id == id) {
            if let Some(message_id) = target_message_id {
                let required_limit = self.session.as_ref().and_then(|file| {
                    chat_limit_for_message(&file.messages, &message_id, self.chat_limit)
                });
                self.close_open_document(window, cx);
                if let Some(required_limit) = required_limit {
                    self.chat_limit = required_limit;
                }
                self.chat_anchor = None;
                self.pending_scroll_message = Some(message_id);
                cx.notify();
            }
            return;
        }
        self.speech.update(cx, |s, cx| s.stop(cx));
        self.close_open_document(window, cx);
        if let Some(session) = self.sessions.iter().find(|session| session.id == id) {
            self.mode = session.mode;
        }
        self.load_session(id, target_message_id, window, cx);
        self.refresh_composer(window, cx);
    }

    fn load_session(
        &mut self,
        id: String,
        target_message_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_request = self.session_request.wrapping_add(1);
        let request = self.session_request;
        self.loading = Some(id.clone());
        let store = self.services.sessions.clone();
        let task = self
            .services
            .runtime
            .spawn_blocking(move || store.load(&id).map_err(|error| error.to_string()));
        cx.spawn_in(window, async move |this, cx| {
            let result = task
                .await
                .map_err(|err| err.to_string())
                .and_then(|result| result);
            let _ = this.update_in(cx, |this, window, cx| {
                if this.session_request != request {
                    return;
                }
                this.loading = None;
                match result {
                    Ok(file) => {
                        let required_limit = target_message_id.as_deref().and_then(|message_id| {
                            chat_limit_for_message(&file.messages, message_id, CHAT_PAGE_SIZE)
                        });
                        let pending_target =
                            required_limit.and_then(|_| target_message_id.clone());
                        this.chat_errors.remove(&None);
                        if let Some(errors) = this.chat_errors.get_mut(&Some(file.id.clone())) {
                            for error in errors {
                                error.position.get_or_insert(file.messages.len());
                            }
                        }
                        this.session = Some(file);
                        this.session_needs_creation = false;
                        this.model_override = None;
                        this.quote = None;
                        this.quote_origin_target = None;
                        this.clear_attachment();
                        this.toast = None;
                        this.reset_chat_scroll();
                        if let (Some(limit), Some(message_id)) = (required_limit, pending_target) {
                            this.chat_limit = limit;
                            this.pending_scroll_message = Some(message_id);
                        } else {
                            this.chat_scroll.scroll_to_bottom();
                        }
                        if this.dialog.is_none()
                            && this.open_document.is_none()
                            && !this
                                .settings_view
                                .as_ref()
                                .is_some_and(|view| view.read(cx).is_open())
                        {
                            this.composer
                                .update(cx, |composer, cx| composer.focus(window, cx));
                        }
                    }
                    Err(error) => {
                        this.new_session(window, cx);
                        this.show_error(
                            ui_fmt!("workspace.history.load_session.history_error",
                                error = error
                            ),
                            cx,
                        );
                        return;
                    }
                }
                this.refresh_composer(window, cx);
            });
        })
        .detach();
    }

    pub(super) fn refresh_pending_session(
        &mut self,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loading.as_deref() == Some(session_id) {
            self.load_session(session_id.to_owned(), None, window, cx);
        }
    }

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
        let today = Local::now().date_naive();
        let mut groups: Vec<AnyElement> = Vec::new();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut group_label: Option<String> = None;
        for (index, session) in self.sessions.iter().take(self.history_limit).enumerate() {
            let label = DateTime::from_timestamp_millis(session.updated_at)
                .map(|updated| day_label(today, updated.with_timezone(&Local).date_naive()))
                .unwrap_or_else(|| ui_text!("workspace.history.day_group.label_5").into());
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
                                    .px(px(20.))
                                    .py(px(12.))
                                    .text_size(px(14.))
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
        let input = cx.new(|cx| InputState::new(window, cx).default_value(title));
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
                .accessibility_label(ui_text!("workspace.history.history_row.chat_action"))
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
                        .child(ui_text!("workspace.history.history_row.name"))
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
                        .child(ui_text!("common.delete"))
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
                            .id("history-title")
                            .flex_1()
                            .min_w_0()
                            .line_height(px(21.))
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

    fn rename_session(
        &mut self,
        id: String,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = value.trim().to_owned();
        if title.is_empty() || self.jobs.contains_key(&id) {
            return;
        }
        let store = self.services.sessions.clone();
        let pending_id = id.clone();
        let pending_title = title.clone();
        let task = self
            .services
            .runtime
            .spawn_blocking(move || store.rename(&pending_id, &pending_title));
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(true)) => {
                        if let Some(file) = this.session.as_mut().filter(|file| file.id == id) {
                            file.title = title;
                        }
                        this.reload_history(window, cx);
                    }
                    Ok(Ok(false)) => {}
                    Ok(Err(error)) => this.show_error(error.to_string(), cx),
                    Err(error) => this.show_error(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn delete_session(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.jobs.contains_key(&id) {
            return;
        }
        let store = self.services.sessions.clone();
        let pending_id = id.clone();
        let task = self
            .services
            .runtime
            .spawn_blocking(move || store.delete(&pending_id));
        self.close_dialog(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(())) => {
                        this.chat_errors.remove(&Some(id.clone()));
                        if this.session.as_ref().is_some_and(|file| file.id == id)
                            || this.loading.as_ref() == Some(&id)
                        {
                            this.new_session(window, cx);
                        }
                        this.reload_history(window, cx);
                    }
                    Ok(Err(error)) => this.show_error(error.to_string(), cx),
                    Err(error) => this.show_error(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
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
                .h(px(32.))
                .flex()
                .items_center()
                .px(px(12.))
                .text_size(px(12.))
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

/// Computes the minimum `chat_limit` required to render `target_message_id` inside `messages`.
/// Returns `None` if the message does not exist in `messages`.
pub(super) fn chat_limit_for_message(
    messages: &[ChatMessage],
    target_message_id: &str,
    current_limit: usize,
) -> Option<usize> {
    let index = messages
        .iter()
        .position(|message| message.id() == target_message_id)?;
    let needed = messages.len().saturating_sub(index);
    Some(current_limit.max(needed))
}

fn day_label(today: NaiveDate, date: NaiveDate) -> String {
    match (today - date).num_days() {
        0 => ui_text!("workspace.history.day_group.label").into(),
        1 => ui_text!("workspace.history.day_group.label_2").into(),
        _ => ui_fmt!("workspace.history.day_group.date",
            year = date.year(),
            month = date.month(),
            day = date.day(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn user_msg(id: &str) -> ChatMessage {
        ChatMessage::User {
            id: id.into(),
            mode: Mode::Translate,
            text: format!("message {id}"),
            attachment: None,
            extra: BTreeMap::new(),
        }
    }

    #[test]
    fn history_groups_by_calendar_day_across_month_boundaries() {
        let today = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        assert_eq!(day_label(today, today), "今日");
        assert_eq!(
            day_label(today, NaiveDate::from_ymd_opt(2025, 12, 31).unwrap()),
            "昨日"
        );
        assert_eq!(
            day_label(today, NaiveDate::from_ymd_opt(2025, 12, 30).unwrap()),
            "2025年12月30日"
        );
    }

    #[test]
    fn new_session_label_matches_active_mode() {
        assert_eq!(new_session_label(Mode::Translate), "新しく翻訳");
        assert_eq!(new_session_label(Mode::Talk), "新しく会話");
        assert_eq!(new_session_label(Mode::Learn), "新しく学習");
    }

    #[test]
    fn chat_limit_expands_for_early_message_in_long_history() {
        let messages: Vec<ChatMessage> = (0..100).map(|i| user_msg(&format!("m-{i}"))).collect();
        // Early message (index 5) requires at least 95 messages to be visible.
        assert_eq!(
            chat_limit_for_message(&messages, "m-5", CHAT_PAGE_SIZE),
            Some(95)
        );
        // Recent message (index 95) keeps the existing page size.
        assert_eq!(
            chat_limit_for_message(&messages, "m-95", CHAT_PAGE_SIZE),
            Some(CHAT_PAGE_SIZE)
        );
        // Same-session jump with an already expanded limit preserves it.
        assert_eq!(chat_limit_for_message(&messages, "m-80", 60), Some(60));
        // Missing message returns None.
        assert_eq!(
            chat_limit_for_message(&messages, "missing", CHAT_PAGE_SIZE),
            None
        );
    }
}
