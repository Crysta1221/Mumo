use super::Workspace;
use crate::{
    assets::PhosphorIcon as I,
    components::{
        ButtonSize, SmoothScrollExt, mumo_icon_button, with_tooltip, with_tooltip_shortcut,
    },
    message::{
        CardActionHandler, MessageControls, conversation_answer, error_card, markdown_view,
        quiz_answers, quiz_prompt_text, quiz_result, transcript_order, user_message,
    },
    typography::{TextRole, TextRoleExt},
};
use crate::{
    composer::{GUTTER, MAX_WIDTH, chat_editor, composer_card, send_button, send_shortcut},
    motion::{EASE_OUT, EASE_SETTLE, PresenceTiming, mix, rgba_alpha},
    window::titlebar::overlay_bounds,
    workspace::render::SidebarLayout,
};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window,
    base::{ElementExt as _, FocusTrapElement, Scrollbar},
    canvas, div, point,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    storage::{ChatMessage, Mode},
    theme::mode_palette,
};
use std::time::{Duration, Instant};

impl Workspace {
    pub(in crate::workspace) fn render_quiz_chat(
        &mut self,
        sidebar: &SidebarLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, f32)> {
        let chat = self.quiz_chat.as_mut()?;
        let enter_to_send = self.settings.enter_to_send;
        if chat.enter_to_send != enter_to_send {
            chat.enter_to_send = enter_to_send;
            chat.draft
                .update(cx, |draft, cx| draft.set_submit_on_enter(enter_to_send, cx));
        }
        let now = Instant::now();
        let reduced = cx.reduce_motion();
        let (opacity, moving) = chat.presence.sample_open(
            chat.open,
            now,
            (
                PresenceTiming::new(200, EASE_SETTLE),
                PresenceTiming::new(140, EASE_OUT),
            ),
            reduced,
        );
        if !chat.presence.is_mounted() {
            self.quiz_chat = None;
            return None;
        }
        let duration = if reduced {
            Duration::ZERO
        } else {
            Duration::from_millis(240)
        };
        chat.expansion.retarget(
            [if chat.maximized { 1. } else { 0. }],
            now,
            duration,
            EASE_SETTLE,
        );
        let ([expanded], resizing) = chat.expansion.sample(now, duration, EASE_SETTLE);
        if moving || resizing {
            window.request_animation_frame();
        }
        let viewport = overlay_bounds(window).size;
        let width = (f32::from(viewport.width) - sidebar.pane_left()).max(0.);
        let height = f32::from(viewport.height);
        let compact_width = (width.min(MAX_WIDTH) - GUTTER * 2.).max(0.);
        let compact_height = (height - GUTTER * 2.).clamp(0., 392.);
        let panel_width = mix(compact_width, width, expanded);
        let panel_height = mix(compact_height, height, expanded);
        let (main_opacity, panel_fill) = chat_layers(expanded, opacity);
        // GPUI applies the request against this frame's measured scroll range.
        // Include the final animation frame and instant (reduced motion) resize.
        if chat.open
            && panel_size_changed(&mut chat.panel_size, (panel_width, panel_height))
            && crate::workspace::render::near_bottom(&chat.scroll)
        {
            chat.scroll.scroll_to_bottom();
        }
        let transcript_extent = chat.scroll_extent.clone();
        let transcript_scroll = chat.scroll.clone();
        let chat = self.quiz_chat.as_ref()?;
        let lift = if reduced { 0. } else { (1. - opacity) * 18. };
        let (symbol, label) = if chat.maximized {
            (I::ArrowsIn, ui_text!("messages.quiz.restore"))
        } else {
            (I::ArrowsOut, ui_text!("messages.quiz.maximize"))
        };
        let quiz = self
            .find_reply(&chat.location.message_id)?
            .quiz()?
            .decoded()?;
        let p = &mode_palette(Mode::Learn, self.scheme);
        let attempt = quiz.attempt.as_ref()?;
        let speech = self.speech.read(cx).controls(&self.settings);
        let entity = cx.weak_entity();
        let id = chat.location.message_id.clone();
        let actions: CardActionHandler = std::rc::Rc::new(move |action, window, cx| {
            let _ = entity.update(cx, |this, cx| this.card_action(&id, action, window, cx));
        });
        let render_markdown = |text: &str, index: usize| {
            let scope = format!("quiz-chat-{}-{index}", chat.location.message_id);
            markdown_view(
                text,
                Some(MessageControls {
                    id: &scope,
                    selection_order: transcript_order(0),
                    speech: &speech,
                    actions: &actions,
                }),
                p,
                self.scheme,
            )
        };
        let field = &chat.draft;
        let chat_palette = &mode_palette(Mode::Talk, self.scheme);
        let busy = chat.pending.is_some();
        let mut list = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .max_w(px(MAX_WIDTH))
            .px(px(GUTTER))
            .py(px(8.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .rounded(px(18.))
                    .p(px(16.))
                    .bg(rgb(p.secondary.rgb()))
                    .text_color(rgb(p.secondary_foreground.rgb()))
                    .child(quiz_prompt_text(quiz.prompt.clone()).font_weight(FontWeight::SEMIBOLD))
                    .children(quiz_answers(quiz, p))
                    .child(quiz_result(
                        attempt,
                        Some(&quiz.question),
                        p,
                        render_markdown(&quiz.explanation_markdown(), 0),
                    )),
            );
        let chat_user =
            |index: usize, question: &str, window: &mut Window, cx: &mut Context<Self>| {
                let message = ChatMessage::User {
                    id: format!("quiz-chat-{}-user-{index}", chat.location.message_id),
                    text: question.to_owned(),
                    mode: Mode::Talk,
                    extra: Default::default(),
                    attachment: None,
                };
                user_message(
                    &message,
                    None,
                    transcript_order(1 + index * 2),
                    chat_palette,
                    window,
                    cx,
                )
            };
        for (index, turn) in chat.turns.iter().enumerate() {
            let scope = format!("quiz-chat-{}-answer-{index}", chat.location.message_id);
            let arrived_at = if index + 1 == chat.turns.len() {
                chat.arrived_at
            } else {
                None
            };
            list = list
                .child(chat_user(index, &turn.question, window, cx))
                .child(conversation_answer(
                    &turn.answer,
                    MessageControls {
                        id: &scope,
                        selection_order: transcript_order(2 + index * 2),
                        speech: &speech,
                        actions: &actions,
                    },
                    chat_palette,
                    self.scheme,
                    arrived_at,
                    window,
                    cx,
                ));
        }
        if let Some(pending) = &chat.pending {
            list = list
                .child(chat_user(chat.turns.len(), &pending.question, window, cx))
                .child(pending.stream.clone());
        }
        let send_label = ui_text!("composer.controls.send");
        let can_send = !busy && !field.read(cx).value().trim().is_empty();
        let send = send_button(send_label, false, can_send, can_send, chat_palette).on_click(
            cx.listener(|this, _, window, cx| {
                this.ask_quiz(window, cx);
                cx.stop_propagation();
            }),
        );
        let send = send_shortcut(send, send_label, enter_to_send, chat_palette);
        let body = div()
            .relative()
            .top(px(lift))
            .w(px(panel_width))
            .h(px(panel_height))
            .flex_shrink_0()
            .rounded(px(28. * (1. - expanded)))
            .rounded_tl(px(mix(28., sidebar.pane_radius(), expanded)))
            .overflow_hidden()
            .when(expanded < 1., |panel| {
                panel
                    .border_1()
                    .border_color(rgba_alpha(p.foreground, 0.12 * (1. - expanded)))
                    .shadow_lg()
            })
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .bg(rgba_alpha(p.content, panel_fill))
            .text_color(rgb(p.foreground.rgb()))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(GUTTER))
                    .py(px(10.))
                    .child(
                        div()
                            .text_role(TextRole::InteractiveItem)
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(chat.title()),
                    )
                    .child(with_tooltip(
                        mumo_icon_button("quiz-chat-size", symbol, label, ButtonSize::Icon, p)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(chat) = &mut this.quiz_chat {
                                    chat.maximized = !chat.maximized;
                                    chat.draft.update(cx, |draft, cx| draft.focus(window, cx));
                                    cx.notify();
                                }
                            })),
                        "quiz-chat-size-tip",
                        label,
                        p,
                    ))
                    .child(with_tooltip_shortcut(
                        mumo_icon_button(
                            "quiz-chat-back",
                            I::X,
                            ui_text!("messages.quiz.back"),
                            ButtonSize::Icon,
                            p,
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_quiz_chat(window, cx)),
                        ),
                        "quiz-chat-back-tip",
                        ui_text!("messages.quiz.back"),
                        &["Esc"],
                        p,
                    )),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .id("quiz-chat-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .smooth_scroll(&chat.scroll)
                            .child(div().flex().justify_center().child(list)),
                    )
                    .when(chat.open, |viewport| {
                        viewport.child(
                            canvas(
                                move |_, window, cx| {
                                    // Measure after the viewport laid out its children. The
                                    // editor can shrink the viewport without resizing the panel.
                                    let max = transcript_scroll.max_offset().y;
                                    let previous = transcript_extent.replace(max);
                                    let offset = transcript_scroll.offset();
                                    if previous != max
                                        && should_follow(previous, offset.y)
                                        && offset.y != -max
                                    {
                                        window.defer(cx, move |window, _| {
                                            if transcript_scroll.offset() == offset
                                                && transcript_scroll.max_offset().y == max
                                            {
                                                transcript_scroll.set_offset(point(offset.x, -max));
                                                window.refresh();
                                            }
                                        });
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size(px(0.)),
                        )
                    })
                    .child(Scrollbar::vertical(&chat.scroll)),
            )
            .child(
                div()
                    .w_full()
                    .max_w(px(MAX_WIDTH))
                    .px(px(GUTTER))
                    .pt(px(8.))
                    .pb(px(GUTTER))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(chat.error.as_ref().map(|err| error_card(p, err.clone())))
                    .child(
                        composer_card(chat_palette)
                            .id("quiz-chat-composer")
                            .child(chat_editor(field, &chat.draft_scroll, panel_height))
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .px(px(12.))
                                    .pt(px(4.))
                                    .pb(px(12.))
                                    .child(send),
                            ),
                    ),
            );
        let panel = div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .justify_end()
            .pb(px(GUTTER * (1. - expanded)))
            .rounded_tl(px(sidebar.pane_radius()))
            .bg(rgba_alpha(p.background, 0.46 * (1. - expanded)))
            .opacity(opacity)
            .child(body);
        let panel = if chat.open {
            panel
                .focus_trap("quiz-chat-focus", &chat.focus)
                .text_selection_scope(chat.selection_scope)
                .into_any_element()
        } else {
            panel.into_any_element()
        };
        Some((panel, main_opacity))
    }
}

fn should_follow(previous: gpui_kit::Pixels, offset: gpui_kit::Pixels) -> bool {
    previous + offset <= px(80.)
}

#[test]
fn transcript_follows_only_when_near_the_previous_bottom() {
    assert!(should_follow(px(400.), px(-320.)));
    assert!(!should_follow(px(400.), px(-319.)));
    assert!(should_follow(px(0.), px(0.)));
}

fn chat_layers(expanded: f32, presence: f32) -> (f32, f32) {
    // Only fade out the parent when the subchat takes over the entire pane.
    let main_opacity = 1. - (2. * expanded).min(1.) * presence;
    let panel_fill = (2. * (1. - expanded)).min(1.);
    (main_opacity, panel_fill)
}

#[cfg(test)]
#[test]
fn compact_chat_stays_opaque_without_hiding_the_parent() {
    for presence in [0., 0.25, 0.5, 1.] {
        assert_eq!(chat_layers(0., presence), (1., 1.));
    }
}

#[cfg(test)]
#[test]
fn expanded_chat_takes_over_the_pane_and_restores_the_parent_on_close() {
    assert_eq!(chat_layers(0.25, 1.), (0.5, 1.));
    assert_eq!(chat_layers(0.5, 1.), (0., 1.));
    assert_eq!(chat_layers(0.75, 1.), (0., 0.5));
    assert_eq!(chat_layers(1., 1.), (0., 0.));
    assert_eq!(chat_layers(1., 0.), (1., 0.));
}

fn panel_size_changed(previous: &mut Option<(f32, f32)>, size: (f32, f32)) -> bool {
    previous.replace(size) != Some(size)
}

#[cfg(test)]
#[test]
fn follows_resize_through_the_final_frame_but_not_when_idle() {
    let mut previous = None;
    for size in [(500., 392.), (600., 480.), (800., 640.), (500., 392.)] {
        assert!(panel_size_changed(&mut previous, size));
        assert!(!panel_size_changed(&mut previous, size));
    }
}
