mod messages;
mod sidebar;

use super::{
    CHAT_PAGE_SIZE, PALETTE_DURATION, SIDEBAR_BREAKPOINT, SIDEBAR_DURATION, SIDEBAR_OPEN_WIDTH,
    SIDEBAR_RAIL_WIDTH, SIDEBAR_SHEET_MOTION, Workspace, attachment::file_drop_overlay,
    reply::MessageRenderContext,
};
use crate::components::SmoothScrollExt;
use crate::components::button::ButtonLabelExt as _;
use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, DialogSize, empty_headline, mumo_button, mumo_dialog,
        mumo_icon_button, mumo_toast, with_tooltip,
    },
    composer::{AttachmentSupport, ComposerSetupState},
    message::mode_divider,
    motion::{EASE, EASE_OUT, EASE_SETTLE, PresenceTiming, mix_palette, rgba_alpha},
    typography::{TextRole, TextRoleExt, ui_font},
};
use gpui_kit::{
    AnyElement, Context, Div, ExternalPaths, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, Window,
    base::{FocusTrapElement, Scrollbar},
    canvas, div, hsla,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    storage::{ChatMessage, Mode},
    theme::mode_palette,
};
use serde_json::Value;
use std::{
    cell::OnceCell,
    collections::HashMap,
    time::{Duration, Instant},
};

pub(super) struct SidebarLayout {
    responsive: bool,
    width: f32,
    label_opacity: f32,
    history_opacity: f32,
    sheet_open: f32,
    sheet_scrim: f32,
}

impl SidebarLayout {
    pub(super) fn pane_left(&self) -> f32 {
        if self.responsive { 0. } else { self.width }
    }

    pub(super) fn pane_radius(&self) -> f32 {
        if self.responsive { 0. } else { 18. }
    }
}

struct FrameViewState<'a> {
    sidebar: &'a SidebarLayout,
    has_bg: bool,
    reduce_motion: bool,
    first: usize,
    pending_scroll_target: Option<&'a str>,
    now: Instant,
}

impl Workspace {
    fn advance_render_animations(
        &mut self,
        now: Instant,
        reduce_motion: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SidebarLayout {
        if self.needs_composer_refresh {
            self.needs_composer_refresh = false;
            self.refresh_composer(window, cx);
        }

        let ([p_t], p_anim) = if reduce_motion {
            ([1.0], false)
        } else {
            self.palette_motion
                .sample(now, PALETTE_DURATION, EASE_SETTLE)
        };
        if p_anim {
            window.request_animation_frame();
        }
        self.palette = mix_palette(&self.palette_from, &self.palette_target, p_t);

        let responsive = window.viewport_size().width < px(SIDEBAR_BREAKPOINT);
        if !responsive && self.sidebar_sheet_open {
            self.close_sidebar_sheet(window, cx);
        }
        let ([side_open], sidebar_moving) = self.sidebar_motion.sample(
            now,
            if reduce_motion {
                Duration::ZERO
            } else {
                SIDEBAR_DURATION
            },
            EASE_SETTLE,
        );
        let (label_opacity, labels_moving) = self.sidebar_labels.sample_open(
            self.sidebar_open,
            now,
            (
                PresenceTiming::new(180, EASE).delay(100),
                PresenceTiming::new(80, EASE),
            ),
            reduce_motion,
        );
        let history_motion = PresenceTiming::new(150, EASE);
        let (history_opacity, history_moving) = self.sidebar_history.sample_open(
            self.sidebar_open,
            now,
            (history_motion, history_motion),
            reduce_motion,
        );
        let (sheet_open, sheet_moving) = self.sidebar_sheet.sample_open(
            responsive && self.sidebar_sheet_open,
            now,
            (SIDEBAR_SHEET_MOTION, SIDEBAR_SHEET_MOTION),
            reduce_motion,
        );
        let scrim_motion = PresenceTiming::new(150, EASE);
        let (sheet_scrim, scrim_moving) = self.sidebar_sheet_scrim.sample_open(
            responsive && self.sidebar_sheet_open,
            now,
            (scrim_motion, scrim_motion),
            reduce_motion,
        );
        if if responsive {
            sheet_moving || scrim_moving
        } else {
            sidebar_moving || labels_moving || history_moving
        } {
            window.request_animation_frame();
        }
        let width = SIDEBAR_RAIL_WIDTH + (SIDEBAR_OPEN_WIDTH - SIDEBAR_RAIL_WIDTH) * side_open;

        SidebarLayout {
            responsive,
            width,
            label_opacity,
            history_opacity,
            sheet_open,
            sheet_scrim,
        }
    }

    fn render_header(&self, cx: &mut Context<Self>) -> Div {
        let palette = self.palette;
        let title = self.session.as_ref().map(|session| session.title.clone());
        div()
            .flex()
            .w_full()
            .h(px(48.))
            .gap(px(4.))
            .items_center()
            .flex_shrink_0()
            .px(px(8.))
            .child(
                mumo_icon_button(
                    "sidebar",
                    I::SidebarSimple,
                    ui_text!("workspace.window.sidebar"),
                    ButtonSize::IconSm,
                    &palette,
                )
                .on_click(cx.listener(|this, _, window, cx| this.toggle_sidebar(window, cx))),
            )
            .when_some(title, |header, title| {
                header.child(with_tooltip(
                    div()
                        .text_role(TextRole::InteractiveItem)
                        .id("session-title")
                        .min_w_0()
                        .truncate()
                        .px(px(8.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title.clone()),
                    "session-title-tip",
                    title,
                    &palette,
                ))
            })
            .when(
                cfg!(windows)
                    && self.services.snapshot.is_some()
                    && self
                        .settings
                        .extra
                        .get("snapshotEnabled")
                        .and_then(Value::as_bool)
                        == Some(true),
                |header| {
                    let hotkey = self
                        .settings
                        .extra
                        .get("snapshotCaptureHotkey")
                        .and_then(Value::as_str)
                        .unwrap_or("Ctrl+Alt+T");
                    header.child(div().flex_1()).child(with_tooltip(
                        mumo_icon_button(
                            "take-snapshot",
                            I::Crop,
                            ui_text!("common.snapshot"),
                            ButtonSize::IconSm,
                            &palette,
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.start_snapshot(window, cx)),
                        ),
                        "take-snapshot-tip",
                        ui_fmt!("workspace.window.snapshot", hotkey = hotkey),
                        &palette,
                    ))
                },
            )
    }

    fn render_scroll_extent(&mut self, skip_auto_bottom: bool) -> AnyElement {
        let latest = self.chat_extent.clone();
        let anchor = self.chat_anchor.take();
        let scroll = self.chat_scroll.clone();
        canvas(
            move |_, window, cx| {
                let max = scroll.max_offset().y;
                let before = latest.replace(max);
                let offset = scroll.offset();
                let next = if let Some((previous_max, previous_offset)) = anchor {
                    Some((previous_offset - (max - previous_max)).clamp(-max, px(0.)))
                } else if !skip_auto_bottom && before != max && before + offset.y <= px(80.) {
                    Some(-max)
                } else {
                    None
                };
                if let Some(target_y) = next.filter(|target| *target != offset.y) {
                    window.defer(cx, move |window, _| {
                        if scroll.offset() == offset && scroll.max_offset().y == max {
                            scroll.set_offset(gpui_kit::point(offset.x, target_y));
                            window.refresh();
                        }
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size(px(1.))
        .into_any_element()
    }

    fn render_mode_unavailable_banner(&self, cx: &mut Context<Self>) -> Option<Div> {
        let palette = self.palette;
        (self.setup_state(self.mode) == ComposerSetupState::ModeNeedsCompatibleModel
            && self.mode != Mode::Translate)
            .then(|| {
                let mode_name = crate::composer::mode_label(self.mode);
                div()
                    .w_full()
                    .max_w(px(768.))
                    .px(px(16.))
                    .pb(px(10.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .px(px(16.))
                            .py(px(12.))
                            .rounded(px(16.))
                            .border_1()
                            .border_color(rgba_alpha(palette.border, 0.85))
                            .bg(rgba_alpha(palette.muted, 0.60))
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_w(px(200.))
                                    .items_start()
                                    .gap(px(10.))
                                    .child(
                                        div()
                                            .mt(px(2.))
                                            .flex_shrink_0()
                                            .text_color(rgb(palette.status.warn.color.rgb()))
                                            .child(icon(I::WarningCircle, 16.)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.))
                                            .child(
                                                div()
                                                    .text_role(TextRole::Secondary)
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(palette.foreground.rgb()))
                                                    .child(ui_fmt!(
                                                        "composer.setup.mode_unavailable_title",
                                                        mode = mode_name
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_role(TextRole::Label)
                                                    .text_color(rgb(palette.muted_foreground.rgb()))
                                                    .child(ui_text!(
                                                        "composer.setup.mode_unavailable_desc"
                                                    )),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .flex_shrink_0()
                                    .child(
                                        mumo_button(
                                            "mode-unavailable-return-translate",
                                            ButtonVariant::Outline,
                                            ButtonSize::Sm,
                                            &palette,
                                        )
                                        .text_label(ui_text!("composer.setup.return_to_translate"))
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.switch_mode(Mode::Translate, window, cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        mumo_button(
                                            "mode-unavailable-add-model",
                                            ButtonVariant::Default,
                                            ButtonSize::Sm,
                                            &palette,
                                        )
                                        .text_label(ui_text!("composer.setup.add_compatible_model"))
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.open_add_provider(window, cx);
                                            }),
                                        ),
                                    ),
                            ),
                    )
            })
    }

    fn render_conversation_pane(
        &mut self,
        frame: &FrameViewState<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.palette;
        let has_chat = self.session.is_some() || self.chat_errors.contains_key(&self.chat_id());
        let chat_scroll = self.chat_scroll.clone();
        let show_update = self.toast.is_none() && self.update_notice.is_some();
        let toast = self.toast.clone().or_else(|| {
            self.update_notice
                .as_ref()
                .map(|version| super::ToastMessage {
                    id: 0,
                    tone: super::ToastTone::Info,
                    text: ui_fmt!("workspace.window.update_available", version = version),
                    title: None,
                })
        });

        let quiz_chat = self.render_quiz_chat(frame.sidebar, window, cx);
        let main_opacity = quiz_chat.as_ref().map_or(1., |(_, opacity)| *opacity);
        let message_elements = self.render_message_list(
            frame.first,
            frame.pending_scroll_target,
            frame.now,
            window,
            cx,
        );
        let scroll_extent = self.render_scroll_extent(frame.pending_scroll_target.is_some());
        let header = self.render_header(cx);
        let preview_banner = self.settings_view.as_ref().and_then(|view| {
            if view.read(cx).is_open() {
                None
            } else {
                view.update(cx, |settings, cx| settings.theme_preview_banner(cx))
            }
        });
        let mode_unavailable_banner = self.render_mode_unavailable_banner(cx);

        // Keep the main view mounted so restoring the panel preserves its scroll and draft.
        let contents = div()
            .size_full()
            .flex()
            .flex_col()
            .opacity(main_opacity)
            .child(header)
            .children(preview_banner)
            .child(if has_chat {
                div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .flex_1()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(
                                div()
                                    .id("conversation-scroll")
                                    .size_full()
                                    .overflow_y_scroll()
                                    .smooth_scroll(&chat_scroll)
                                    .child(
                                        div()
                                            .relative()
                                            .flex()
                                            .flex_col()
                                            .gap(px(16.))
                                            .max_w(px(768.))
                                            .mx_auto()
                                            .px(px(16.))
                                            .pt(px(24.))
                                            .pb(px(24.))
                                            .children(message_elements),
                                    ),
                            )
                            .child(scroll_extent)
                            .child(Scrollbar::vertical(&chat_scroll)),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .children(mode_unavailable_banner)
                            .child(self.composer.clone()),
                    )
            } else {
                div().flex_1().min_h_0().child(
                    div()
                        .id("empty-conversation-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_h_full()
                                .items_center()
                                .justify_center()
                                .py(px(16.))
                                .gap(px(8.))
                                .child(
                                    empty_headline("empty-headline", self.mode, &palette).animate(
                                        crate::settings::empty_headline_animation_enabled(
                                            &self.settings,
                                        ),
                                    ),
                                )
                                .children(mode_unavailable_banner)
                                .child(
                                    div()
                                        .relative()
                                        .w_full()
                                        .max_w(px(768.))
                                        .child(self.composer.clone())
                                        .child(
                                            div()
                                                .mt(px(-2.))
                                                .flex()
                                                .flex_wrap()
                                                .justify_center()
                                                .px(px(16.))
                                                .gap(px(8.))
                                                .children(self.starters(cx)),
                                        ),
                                ),
                        ),
                )
            });

        div()
            .id("conversation-pane")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .rounded_tl(px(frame.sidebar.pane_radius()))
            .when(!frame.has_bg, |view| view.bg(rgb(palette.content.rgb())))
            .child(contents)
            .children(quiz_chat.map(|(panel, _)| panel))
            .child(
                mumo_toast("workspace-toast", toast, &palette)
                    .when(show_update, |toast| {
                        let label = ui_text!("workspace.window.update_details");
                        toast.action(
                            mumo_button(
                                "update-details",
                                ButtonVariant::Secondary,
                                ButtonSize::Xs,
                                &palette,
                            )
                            .accessibility_label(label)
                            .child(label)
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.open_settings(
                                        crate::settings::SettingsSection::About,
                                        window,
                                        cx,
                                    );
                                },
                            )),
                        )
                    })
                    .on_dismiss(cx.listener(|this, _, _, cx| {
                        if this.toast.take().is_none() {
                            this.update_notice = None;
                        }
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_document_modal(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let palette = self.palette;
        self.open_document
            .as_ref()
            .map(|(_, doc_view, _)| {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(doc_view.clone())
                    .into_any_element()
            })
            .or_else(|| self.text_panel(window, cx))
            .map(|doc_panel| {
                mumo_dialog(
                    "document-modal",
                    true,
                    DialogSize::FullscreenBelowTitlebar,
                    &palette,
                    self.scheme,
                    doc_panel,
                )
                .on_dismiss(cx.listener(|this, _, window, cx| {
                    this.close_open_document(window, cx);
                    this.composer.update(cx, |c, cx| c.focus(window, cx));
                    cx.notify();
                }))
                .into_any_element()
            })
    }

    fn render_body(
        &mut self,
        frame: &FrameViewState<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if let Some(onboarding) = &self.onboarding_view {
            return div()
                .relative()
                .min_h_0()
                .min_w_0()
                .flex_1()
                .flex()
                .overflow_hidden()
                .child(onboarding.clone());
        }

        let settings_open = self
            .settings_view
            .as_ref()
            .is_some_and(|settings| settings.read(cx).is_open());
        let modal_open = settings_open
            || self.dialog.is_some()
            || self.open_document.is_some()
            || self.open_text.is_some();
        let drop_blocked = self.quiz_chat.is_some()
            || self.loading.is_some()
            || self.reading_attachment
            || modal_open
            || (frame.sidebar.responsive && self.sidebar_sheet_open);
        let support = if drop_blocked {
            AttachmentSupport::NONE
        } else {
            self.attachment_support_for(self.mode, &self.setup_state(self.mode))
        };
        let drop_palette = mode_palette(self.mode, self.scheme);
        let drop_overlay = support
            .any()
            .then(|| file_drop_overlay(self.mode, support, &drop_palette));

        let active_conversation = self.render_conversation_pane(frame, window, cx);
        let sidebar_wide = self.render_sidebar_wide(frame.sidebar, frame.has_bg, window, cx);
        let sidebar_narrow = self.render_sidebar_narrow(
            frame.sidebar,
            frame.has_bg,
            frame.reduce_motion,
            window,
            cx,
        );
        let doc_modal = self.render_document_modal(window, cx);

        div()
            .relative()
            .min_h_0()
            .min_w_0()
            .flex_1()
            .flex()
            .overflow_hidden()
            .can_drop(move |value, _, _| {
                !drop_blocked
                    && value
                        .downcast_ref::<ExternalPaths>()
                        .is_some_and(|files| !files.paths().is_empty())
            })
            .on_drop::<ExternalPaths>(cx.listener(|this, paths, window, cx| {
                this.attach_from_paths(paths, window, cx);
            }))
            .child(
                div()
                    .id("workspace-content")
                    .when(modal_open, crate::components::dialog::hide_modal_background)
                    .relative()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .children(sidebar_wide)
                    .child(active_conversation)
                    .children(sidebar_narrow)
                    .children(drop_overlay),
            )
            .when_some(doc_modal, |root, modal| root.child(modal))
            .when_some(
                self.dialog
                    .as_ref()
                    .map(|dialog| (dialog, true))
                    .or_else(|| {
                        self.closing_dialog
                            .as_ref()
                            .map(|(dialog, _)| (dialog, false))
                    }),
                |root, (dialog, open)| root.child(dialog.render(self, open, window, cx)),
            )
            .when_some(self.settings_view.as_ref(), |root, settings| {
                root.child(settings.clone())
            })
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        let sidebar = self.advance_render_animations(now, reduce_motion, window, cx);

        let pending_scroll_target = self.pending_scroll_message.clone();
        let first = self.first_visible_message(pending_scroll_target.as_deref());
        self.sync_visible_quizzes(first, window, cx);

        let bg_image_layer = self.background.render(&self.settings, window, cx);
        let has_bg = bg_image_layer.is_some();
        let palette = self.palette;

        let frame = FrameViewState {
            sidebar: &sidebar,
            has_bg,
            reduce_motion,
            first,
            pending_scroll_target: pending_scroll_target.as_deref(),
            now,
        };
        let body = self.render_body(&frame, window, cx);

        div()
            .text_role(TextRole::UiBody)
            .id("workspace")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .overflow_hidden()
            .bg(rgb(palette.background.rgb()))
            .text_color(rgb(palette.foreground.rgb()))
            .font(ui_font())
            .key_context("Workspace")
            .capture_key_down(
                cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if this.shortcuts(&event.keystroke, window, cx) {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }),
            )
            .when(has_bg && self.onboarding_view.is_none(), |root| {
                // Composite the same image opacity over both surfaces, as in the Tauri shell.
                root.child(
                    div()
                        .absolute()
                        .top(crate::window::titlebar::overlay_bounds(window).top())
                        .left(px(sidebar.pane_left()))
                        .right_0()
                        .bottom_0()
                        .rounded_tl(px(sidebar.pane_radius()))
                        .bg(rgb(palette.content.rgb())),
                )
            })
            .when(self.onboarding_view.is_none(), |root| {
                root.children(bg_image_layer)
            })
            .when(cfg!(windows), |root| {
                root.child(crate::window::titlebar::titlebar(window, &self.palette))
            })
            .child(body)
    }
}

pub(super) fn near_bottom(scroll: &ScrollHandle) -> bool {
    scroll.max_offset().y + scroll.offset().y <= px(80.)
}
