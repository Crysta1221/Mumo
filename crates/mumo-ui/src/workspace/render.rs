use super::attachment::{file_drop_overlay, is_supported_attachment_path};
use super::{
    CHAT_PAGE_SIZE, PALETTE_DURATION, SIDEBAR_BREAKPOINT, SIDEBAR_DURATION, SIDEBAR_OPEN_WIDTH,
    SIDEBAR_RAIL_WIDTH, SIDEBAR_SHEET_MOTION, Workspace,
};
use crate::components::SmoothScrollExt;
use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, DialogSize, mumo_button, mumo_dialog, mumo_icon_button,
        mumo_toast, with_tooltip,
    },
    composer::ComposerSetupState,
    message::mode_divider,
    motion::{EASE, EASE_OUT, EASE_SETTLE, PresenceTiming, mix_palette, rgba_alpha},
};
use gpui_kit::{
    AnyElement, Context, ExternalPaths, FontFallbacks, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, Window,
    base::{FocusTrapElement, Scrollbar},
    canvas, div, font, hsla,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    storage::{ChatMessage, Mode},
    theme::mode_palette,
};
use serde_json::Value;
use std::time::{Duration, Instant};

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.needs_composer_refresh {
            self.needs_composer_refresh = false;
            self.refresh_composer(window, cx);
        }

        let ([p_t], p_anim) = if cx.reduce_motion() {
            ([1.0], false)
        } else {
            self.palette_motion
                .sample(Instant::now(), PALETTE_DURATION, EASE_SETTLE)
        };
        if p_anim {
            window.request_animation_frame();
        }
        self.palette = mix_palette(&self.palette_from, &self.palette_target, p_t);

        let pending_scroll_target = self.pending_scroll_message.clone();
        let first = self.session.as_ref().map_or(0, |session| {
            let base = session.messages.len().saturating_sub(self.chat_limit);
            if let Some(target_id) = pending_scroll_target.as_deref()
                && let Some(pos) = session
                    .messages
                    .iter()
                    .position(|msg| msg.id() == target_id)
            {
                base.min(pos)
            } else {
                base
            }
        });

        let quiz_specs: Vec<(String, bool)> = self
            .session
            .as_ref()
            .map(|file| {
                file.messages[first..]
                    .iter()
                    .filter_map(|message| match message {
                        ChatMessage::Assistant {
                            id,
                            reply: Some(reply),
                            ..
                        } if reply["type"] == "quiz" => Some((
                            id.clone(),
                            reply["kind"] == "fill"
                                && reply["attempt"].is_null()
                                && reply["superseded"] != true,
                        )),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Self::sync_quiz_ui(&mut self.quiz_ui, &quiz_specs, window, cx);

        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        let responsive_sidebar = window.viewport_size().width < px(SIDEBAR_BREAKPOINT);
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
            false,
        );
        let (sheet_open, sheet_moving) = self.sidebar_sheet.sample_open(
            responsive_sidebar && self.sidebar_sheet_open,
            now,
            (SIDEBAR_SHEET_MOTION, SIDEBAR_SHEET_MOTION),
            false,
        );
        let scrim_motion = PresenceTiming::new(150, EASE);
        let (sheet_scrim, scrim_moving) = self.sidebar_sheet_scrim.sample_open(
            responsive_sidebar && self.sidebar_sheet_open,
            now,
            (scrim_motion, scrim_motion),
            false,
        );
        if if responsive_sidebar {
            sheet_moving || scrim_moving
        } else {
            sidebar_moving || labels_moving || history_moving
        } {
            window.request_animation_frame();
        }
        let sidebar_width =
            SIDEBAR_RAIL_WIDTH + (SIDEBAR_OPEN_WIDTH - SIDEBAR_RAIL_WIDTH) * side_open;

        let speech = self.speech.read(cx).controls(&self.settings);
        let bg_image_layer = self.background.render(&self.settings, window, cx);
        let has_bg = bg_image_layer.is_some();

        let palette = self.palette;
        let title = self.session.as_ref().map(|session| session.title.clone());
        let running = self
            .session
            .as_ref()
            .and_then(|file| self.jobs.get(&file.id));
        let retry = running.and_then(|job| job.retrying.as_ref().map(|id| (id, &job.stream)));
        let pending = self.session.as_ref().and_then(|file| {
            self.jobs
                .get(&file.id)
                .filter(|job| {
                    !file
                        .messages
                        .iter()
                        .any(|message| message.id() == job.user.id())
                })
                .map(|job| (&job.user, job.stream.clone()))
        });
        let errors = self.chat_errors.get(&self.chat_id());
        let has_chat = self.session.is_some() || errors.is_some();
        let chat_scroll = self.chat_scroll.clone();
        let messages = self
            .session
            .as_ref()
            .map_or(&[][..], |file| file.messages.as_slice());
        let workspace_weak = cx.weak_entity();
        let mut message_elements: Vec<AnyElement> = Vec::with_capacity(messages.len() - first + 2);
        let mut prev_mode = first
            .checked_sub(1)
            .and_then(|index| messages.get(index))
            .map(ChatMessage::mode);
        if first > 0 && self.chat_anchor.is_none() {
            let viewport = chat_scroll.clone();
            let workspace = workspace_weak.clone();
            let request = self.session_request;
            let limit = self.chat_limit;
            // Match the browser's top overscan so a page is loaded before the last visible row.
            message_elements.push(
                canvas(
                    move |bounds, window, cx| {
                        if bounds.origin.y + px(120.) >= viewport.bounds().top() {
                            let previous = (viewport.max_offset().y, viewport.offset().y);
                            window.defer(cx, move |_, cx| {
                                let _ = workspace.update(cx, |this, cx| {
                                    if this.session_request == request
                                        && this.chat_limit == limit
                                        && this.chat_anchor.is_none()
                                    {
                                        this.chat_anchor = Some(previous);
                                        this.chat_limit += CHAT_PAGE_SIZE;
                                        cx.notify();
                                    }
                                });
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size(px(1.))
                .into_any_element(),
            );
        }
        let mut errors = errors.into_iter().flatten().peekable();
        let mut append_errors = |elements: &mut Vec<AnyElement>, index: usize| {
            while let Some(error) = errors
                .next_if(|e| e.position.unwrap_or(messages.len()).min(messages.len()) <= index)
            {
                if error.position.is_some_and(|pos| pos < first) {
                    continue;
                }
                elements.push(crate::message::error_card(
                    &palette,
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(palette.destructive.rgb()))
                                .child(icon(I::WarningCircle, 16.)),
                        )
                        .child(div().flex_1().min_w_0().child(error.message.clone())),
                ));
            }
        };
        for (index, message) in messages.iter().enumerate().skip(first) {
            append_errors(&mut message_elements, index);
            if prev_mode != Some(message.mode()) {
                message_elements.push(mode_divider(
                    message.mode(),
                    prev_mode.is_some(),
                    self.scheme,
                ));
                prev_mode = Some(message.mode());
            }
            if let Some((id, stream)) = retry
                && message.id() == id
            {
                message_elements.push(stream.clone().into_any_element());
                continue;
            }
            let previous = index.checked_sub(1).and_then(|index| messages.get(index));
            let next = messages.get(index + 1);
            let msg_el = self.message(
                message,
                [previous, next],
                &speech,
                workspace_weak.clone(),
                window,
                cx,
            );
            if pending_scroll_target.as_deref() == Some(message.id()) {
                let viewport = chat_scroll.clone();
                let workspace = workspace_weak.clone();
                let target_id = message.id().to_owned();
                message_elements.push(
                    div()
                        .relative()
                        .w_full()
                        .child(msg_el)
                        .child(
                            canvas(
                                move |bounds, window, cx| {
                                    let max = viewport.max_offset().y;
                                    let offset = viewport.offset();
                                    let target_top =
                                        bounds.origin.y - viewport.bounds().top() - offset.y;
                                    let desired_y =
                                        -(target_top - px(24.)).clamp(px(0.), max.max(px(0.)));
                                    let workspace = workspace.clone();
                                    let target_id = target_id.clone();
                                    let viewport = viewport.clone();
                                    window.defer(cx, move |window, cx| {
                                        viewport.set_offset(gpui_kit::point(offset.x, desired_y));
                                        let _ = workspace.update(cx, |this, _| {
                                            if this.pending_scroll_message.as_deref()
                                                == Some(target_id.as_str())
                                            {
                                                this.pending_scroll_message = None;
                                            }
                                        });
                                        window.refresh();
                                    });
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size(px(1.)),
                        )
                        .into_any_element(),
                );
            } else {
                message_elements.push(msg_el);
            }
        }
        append_errors(&mut message_elements, messages.len());
        if let Some((pending_user, stream)) = pending {
            if prev_mode != Some(pending_user.mode()) {
                message_elements.push(mode_divider(
                    pending_user.mode(),
                    prev_mode.is_some(),
                    self.scheme,
                ));
            }
            let arrival = crate::motion::entrance(
                running.map(|job| job.started_at),
                now,
                Duration::ZERO,
                Duration::from_millis(150),
                EASE_OUT,
                window,
                cx,
            );
            message_elements.push(
                div()
                    .relative()
                    .top(px(8. * (1. - arrival)))
                    .opacity(arrival)
                    .child(self.message(
                        pending_user,
                        [None, None],
                        &speech,
                        workspace_weak,
                        window,
                        cx,
                    ))
                    .into_any_element(),
            );
            message_elements.push(stream.into_any_element());
        }

        let drop_blocked = self.loading.is_some()
            || self.reading_attachment
            || self.onboarding_view.is_some()
            || self
                .settings_view
                .as_ref()
                .is_some_and(|settings| settings.read(cx).is_open())
            || self.dialog.is_some()
            || self.open_document.is_some()
            || (responsive_sidebar && self.sidebar_sheet_open);
        let support = if drop_blocked {
            (false, false)
        } else {
            self.composer.read(cx).attachment_support()
        };
        let drop_palette = mode_palette(self.mode, self.scheme);
        let drop_overlay =
            (support.0 || support.1).then(|| file_drop_overlay(self.mode, support, &drop_palette));
        let toast = self.toast.clone();

        let header = div()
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
                    ui_text!("workspace.window.render.sidebar"),
                    ButtonSize::IconSm,
                    &palette,
                )
                .on_click(cx.listener(|this, _, window, cx| this.toggle_sidebar(window, cx))),
            )
            .when_some(title, |header, title| {
                header.child(with_tooltip(
                    div()
                        .id("session-title")
                        .truncate()
                        .px(px(8.))
                        .text_size(px(14.))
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
                        ui_fmt!("workspace.window.render.snapshot", hotkey = hotkey),
                        &palette,
                    ))
                },
            );

        let scroll_extent = {
            let latest = self.chat_extent.clone();
            let anchor = self.chat_anchor.take();
            let skip_auto_bottom = pending_scroll_target.is_some();
            let scroll = chat_scroll.clone();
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
        };

        let preview_banner = self.settings_view.as_ref().and_then(|view| {
            if view.read(cx).is_open() {
                None
            } else {
                view.update(cx, |settings, cx| settings.theme_preview_banner(cx))
            }
        });
        let mode_unavailable_banner = (self.setup_state(self.mode)
            == ComposerSetupState::ModeNeedsCompatibleModel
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
                                                    .text_size(px(13.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(palette.foreground.rgb()))
                                                    .child(ui_fmt!(
                                                        "composer.setup.mode_unavailable_title",
                                                        mode = mode_name
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .line_height(px(18.))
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
                                        .child(ui_text!("composer.setup.return_to_translate"))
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
                                        .child(ui_text!("composer.setup.add_compatible_model"))
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.open_add_provider(window, cx);
                                            }),
                                        ),
                                    ),
                            ),
                    )
            });

        let active_conversation = div()
            .id("conversation-pane")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .when(!responsive_sidebar, |view| view.rounded_tl(px(18.)))
            .when(!has_bg, |view| view.bg(rgb(palette.content.rgb())))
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
                div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .pb(px(48.))
                    .gap(px(8.))
                    .children(mode_unavailable_banner)
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .max_w(px(768.))
                            .child(self.composer.clone())
                            .child(
                                div()
                                    .absolute()
                                    .top_full()
                                    .left_0()
                                    .right_0()
                                    .mt(px(-2.))
                                    .flex()
                                    .flex_wrap()
                                    .justify_center()
                                    .px(px(16.))
                                    .gap(px(8.))
                                    .children(self.starters(cx)),
                            ),
                    )
            })
            .child(
                mumo_toast("workspace-toast", toast, &palette).on_dismiss(cx.listener(
                    |this, _, _, cx| {
                        this.toast = None;
                        cx.notify();
                    },
                )),
            );

        let sidebar_wide = (!responsive_sidebar).then(|| {
            div()
                .h_full()
                .w(px(sidebar_width))
                .flex_shrink_0()
                .overflow_hidden()
                .child(self.sidebar(
                    sidebar_width,
                    false,
                    has_bg,
                    (label_opacity, history_opacity),
                    window,
                    cx,
                ))
        });

        let sidebar_narrow = (responsive_sidebar && self.sidebar_sheet.is_mounted()).then(|| {
            let viewport_width = f32::from(window.viewport_size().width);
            let width = if viewport_width >= 640. {
                (viewport_width * 0.75).min(384.)
            } else {
                viewport_width * 0.75
            };
            let offset = if reduce_motion {
                px(0.)
            } else {
                px(-40.0 * (1.0 - sheet_open))
            };
            let sheet_active = self.sidebar_sheet_open;
            let contents = div()
                .id("narrow-sidebar-focus")
                .track_focus(&self.sidebar_sheet_focus)
                .size_full()
                .child(self.sidebar(width, true, has_bg, (1.0, 1.0), window, cx));
            let contents = if sheet_active {
                contents
                    .focus_trap("narrow-sidebar-trap", &self.sidebar_sheet_focus)
                    .into_any_element()
            } else {
                contents.into_any_element()
            };
            div()
                .id("narrow-sidebar-scrim")
                .absolute()
                .inset_0()
                .occlude()
                .bg(hsla(
                    0.0,
                    0.0,
                    0.0,
                    (if self.scheme.is_dark() { 0.55 } else { 0.35 }) * sheet_scrim,
                ))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_sidebar_sheet(window, cx);
                }))
                .child(
                    div()
                        .id("narrow-sidebar-sheet")
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(offset)
                        .w(px(width))
                        .opacity(sheet_open)
                        .shadow_lg()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(contents),
                )
                .when(!sheet_active, |layer| {
                    layer.child(div().absolute().inset_0().occlude())
                })
        });

        let doc_modal = self.open_document.as_ref().map(|(_, doc_view, _)| {
            let doc_panel = div().size_full().flex().flex_col().child(doc_view.clone());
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
        });

        let body = if let Some(onboarding) = &self.onboarding_view {
            div()
                .relative()
                .min_h_0()
                .min_w_0()
                .flex_1()
                .flex()
                .overflow_hidden()
                .child(onboarding.clone())
        } else {
            div()
                .relative()
                .min_h_0()
                .min_w_0()
                .flex_1()
                .flex()
                .overflow_hidden()
                .can_drop(move |value, _, _| {
                    !drop_blocked
                        && value.downcast_ref::<ExternalPaths>().is_some_and(|files| {
                            files
                                .paths()
                                .iter()
                                .any(|path| is_supported_attachment_path(path))
                        })
                })
                .on_drop::<ExternalPaths>(cx.listener(|this, paths, window, cx| {
                    this.attach_from_paths(paths, window, cx);
                }))
                .children(sidebar_wide)
                .child(active_conversation)
                .children(sidebar_narrow)
                .children(drop_overlay)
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
        };

        div()
            .id("workspace")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .overflow_hidden()
            .bg(rgb(palette.background.rgb()))
            .text_color(rgb(palette.foreground.rgb()))
            .font(gpui_kit::Font {
                fallbacks: Some(FontFallbacks::from_fonts(vec![
                    "Yu Gothic UI".into(),
                    "Meiryo UI".into(),
                    "Noto Sans CJK JP".into(),
                ])),
                ..font("Figtree")
            })
            .text_size(px(14.))
            .line_height(px(21.))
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
                        .top(crate::titlebar::overlay_bounds(window).top())
                        .left(px(if responsive_sidebar {
                            0.
                        } else {
                            sidebar_width
                        }))
                        .right_0()
                        .bottom_0()
                        .when(!responsive_sidebar, |surface| surface.rounded_tl(px(18.)))
                        .bg(rgb(palette.content.rgb())),
                )
            })
            .when(self.onboarding_view.is_none(), |root| {
                root.children(bg_image_layer)
            })
            .when(cfg!(windows), |root| {
                root.child(crate::titlebar::titlebar(window, self.scheme.is_dark()))
            })
            .child(body)
    }
}

pub(super) fn near_bottom(scroll: &ScrollHandle) -> bool {
    scroll.max_offset().y + scroll.offset().y <= px(80.)
}
