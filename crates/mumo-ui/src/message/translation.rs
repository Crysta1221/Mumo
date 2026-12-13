use super::{CardAction, MessageState, copy_button, speak_button};
use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, flag_image, icon, icon_weighted},
    components::{ButtonSize, ButtonVariant, mumo_button, result_card, reveal},
    motion::{EASE_SETTLE, rgba_alpha},
};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, Div, FontWeight, HighlightStyle, Hsla,
    InteractiveElement, IntoElement, ParentElement, ScrollHandle, SharedString, Styled, Window,
    base::SelectableText, canvas, div, img, point, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{
    harness::types::QuoteInput,
    language::{AUTO_SOURCE, find_language},
    style::StyleMark,
    theme::{StatusColor, ThemePalette},
};
use serde_json::Value;
use std::time::{Duration, Instant};

pub(super) fn small_flag(language: &str) -> AnyElement {
    if language == AUTO_SOURCE {
        return icon(I::Sparkle, 14.).into_any_element();
    }
    if let Some(image) = find_language(language)
        .and_then(|lang| lang.flag)
        .and_then(|code| flag_image(code, 28))
    {
        return img(image)
            .w(px(14.))
            .h(px(14.))
            .rounded_full()
            .flex_shrink_0()
            .into_any_element();
    }
    div().into_any_element()
}

pub(super) fn language_pair(source: &str, target: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .child(small_flag(source))
        .child(crate::i18n::language_label_by_name(source).to_owned())
        .child("→")
        .child(small_flag(target))
        .child(crate::i18n::language_label_by_name(target).to_owned())
}

fn render_style_mark(mark_str: &str, size_px: f32) -> Div {
    let inner = match StyleMark::parse(mark_str) {
        StyleMark::Emoji(emoji) => div()
            .text_size(px(size_px))
            .line_height(px(size_px))
            .child(emoji.to_owned()),
        StyleMark::Icon(name) => I::from_pascal_name(name)
            .map(|symbol| icon(symbol, size_px))
            .unwrap_or_else(|| div().text_size(px(size_px)).child("📝")),
    };
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(inner)
}

pub(super) fn translation_card(
    id: &str,
    reply: &Value,
    palette: &ThemePalette,
    state: &MessageState,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let text = reply["text"].as_str().unwrap_or("");
    let source = reply["detectedLanguage"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| reply["source"].as_str())
        .unwrap_or(AUTO_SOURCE);
    let target = reply["target"].as_str().unwrap_or("日本語");
    let translation_only = reply["translationOnly"] == true;
    let style = if translation_only {
        ""
    } else {
        reply["style"].as_str().unwrap_or("")
    };
    let style_mark = (!style.is_empty())
        .then(|| (state.style_mark)(style))
        .flatten();
    let model_name = reply["modelName"].as_str().unwrap_or("");

    let tab = language_pair(source, target)
        .text_color(rgb(palette.secondary_foreground.rgb()))
        .when(!style.is_empty(), |row| {
            row.child(
                div()
                    .mx(px(2.))
                    .w(px(1.))
                    .h(px(12.))
                    .bg(rgba_alpha(palette.secondary_foreground, 0.25)),
            )
            .child(ui_text!("messages.translation.translation_card.style"))
            .when_some(style_mark, |r, mark| r.child(render_style_mark(mark, 13.)))
            .child(style.to_owned())
        });

    let speak_slot = format!("{id}-translation");
    let speak_btn = speak_button(
        SharedString::from(format!("{id}-speak-btn")),
        speak_slot.clone(),
        text.to_owned(),
        target.to_owned(),
        palette,
        state,
    );
    let copy_btn = copy_button(
        SharedString::from(format!("{id}-copy-btn")),
        text.to_owned(),
        palette,
        window,
        cx,
    );

    let quote_make = |intent: &str| QuoteInput {
        text: text.to_owned(),
        intent: intent.to_owned(),
        style: (!style.is_empty()).then(|| style.to_owned()),
        style_instruction: None,
        target: Some(target.to_owned()),
    };
    let adjust_quote = quote_make("adjust");
    let ask_quote = quote_make("ask");
    let actions_adjust = state.actions.clone();
    let actions_ask = state.actions.clone();
    let actions_back = state.actions.clone();

    let back_active = state.back_open;
    let back_hover = rgba_alpha(palette.primary, if back_active { 0.9 } else { 0.15 });
    let back_foreground = if back_active {
        palette.primary_foreground
    } else {
        palette.primary
    };
    let back_btn = mumo_button(
        SharedString::from(format!("{id}-back-toggle")),
        ButtonVariant::Ghost,
        ButtonSize::Sm,
        palette,
    )
    .gap(px(6.))
    .font_weight(FontWeight::NORMAL)
    .border_1()
    .border_dashed()
    .cursor_pointer()
    .selected(back_active)
    .border_color(if back_active {
        rgba_alpha(palette.primary_foreground, 0.50)
    } else {
        rgba_alpha(palette.primary, 0.60)
    })
    .bg(if back_active {
        rgb(palette.primary.rgb()).into()
    } else {
        rgba_alpha(palette.primary, 0.10)
    })
    .text_color(rgb(back_foreground.rgb()))
    .hover(move |style| style.bg(back_hover).text_color(rgb(back_foreground.rgb())))
    .child(icon(I::ArrowsLeftRight, 16.))
    .child(ui_text!(
        "messages.translation.translation_card.back_translation"
    ))
    .on_click(move |_, window, cx| actions_back(CardAction::ToggleBack, window, cx));

    let notes: Vec<_> = reply["notes"].as_array().into_iter().flatten().collect();

    let back = back_section(reply, palette, state, window, cx)
        .children(track_back_reveal(reply, state, window, cx));

    let body = div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .child(
            div()
                .px(px(18.))
                .pt(px(14.))
                .pb(px(4.))
                .text_size(px(17.))
                .line_height(px(30.))
                .child(SelectableText::new(
                    SharedString::from(id.to_owned()),
                    text.to_owned(),
                )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .px(px(12.))
                .pb(px(10.))
                .text_color(rgb(palette.muted_foreground.rgb()))
                .child(copy_btn)
                .child(speak_btn)
                .when(!model_name.is_empty(), |row| {
                    row.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .pl(px(6.))
                            .text_size(px(12.))
                            .child(model_name.to_owned()),
                    )
                })
                .child(div().flex_1())
                .when(!translation_only, |row| {
                    row.child(
                        mumo_button(
                            SharedString::from(format!("{id}-adjust")),
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            palette,
                        )
                        .child(icon(I::PencilSimple, 15.))
                        .child(ui_text!("messages.translation.adjust"))
                        .on_click(move |_, window, cx| {
                            actions_adjust(
                                CardAction::QuoteAdjust(adjust_quote.clone()),
                                window,
                                cx,
                            )
                        }),
                    )
                    .child(
                        mumo_button(
                            SharedString::from(format!("{id}-ask")),
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            palette,
                        )
                        .child(icon(I::ChatsCircle, 15.))
                        .child(ui_text!("messages.translation.ask"))
                        .on_click(move |_, window, cx| {
                            actions_ask(CardAction::QuoteAsk(ask_quote.clone()), window, cx)
                        }),
                    )
                })
                .child(back_btn),
        )
        .when(!notes.is_empty(), |col| {
            col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .px(px(18.))
                    .pb(px(14.))
                    .children(notes.into_iter().enumerate().map(|(index, note)| {
                        let term = note["term"].as_str().unwrap_or("");
                        let detail = note["text"].as_str().unwrap_or("");
                        let text = SelectableText::new(
                            (SharedString::from(format!("{id}-translation-note")), index),
                            format!("{term} {detail}"),
                        )
                        .highlights([(
                            0..term.len(),
                            HighlightStyle {
                                font_weight: Some(FontWeight::SEMIBOLD),
                                ..HighlightStyle::default()
                            },
                        )]);
                        div()
                            .flex()
                            .items_start()
                            .gap(px(10.))
                            .text_size(px(15.2))
                            .line_height(px(25.84))
                            .child(
                                div()
                                    .mt(px(12.))
                                    .size(px(6.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(rgb(palette.primary.rgb())),
                            )
                            .child(div().min_w_0().flex_1().child(text))
                    })),
            )
        })
        .child(reveal(
            SharedString::from(format!("back-reveal-{id}")),
            state.back_open,
            back,
        ));

    result_card(palette, body).tab(tab).into_any_element()
}

fn track_back_reveal(
    reply: &Value,
    message: &MessageState<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let phase = if !message.back_open {
        0
    } else if message.back_busy {
        1
    } else if reply["backError"].is_string() {
        2
    } else {
        3
    };
    let key = SharedString::from(format!("back-scroll-{}", message.id));
    let state = window.use_keyed_state(key, cx, |_, _| (phase, None::<Instant>));
    let now = Instant::now();
    let reduced = cx.reduce_motion();
    let ready = state.update(cx, |(previous, scheduled), _| {
        if *previous != phase {
            *previous = phase;
            *scheduled = (phase != 0).then_some(
                now + if reduced {
                    Duration::ZERO
                } else {
                    Duration::from_millis(290)
                },
            );
        }
        if let Some(deadline) = scheduled {
            if now < *deadline {
                window.request_animation_frame();
                return false;
            }
            *scheduled = None;
            return true;
        }
        false
    });
    if !ready {
        return None;
    }

    let scroll = message.back_scroll.clone();
    Some(
        canvas(
            move |bounds, window, cx| {
                let viewport = scroll.bounds();
                let current = scroll.offset().y;
                let distance = if bounds.top() < viewport.top() {
                    viewport.top() - bounds.top()
                } else if bounds.bottom() > viewport.bottom() {
                    (viewport.bottom() - bounds.bottom()).max(viewport.top() - bounds.top())
                } else {
                    return;
                };
                let target = (current + distance).clamp(-scroll.max_offset().y, px(0.));
                if (target - current).abs() < px(1.) {
                    return;
                }
                window.defer(cx, move |window, cx| {
                    if reduced {
                        scroll.set_offset(point(scroll.offset().x, target));
                        window.refresh();
                    } else {
                        glide_to(scroll, current, target, window, cx);
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element(),
    )
}

fn glide_to(
    scroll: ScrollHandle,
    start: gpui_kit::Pixels,
    target: gpui_kit::Pixels,
    window: &Window,
    cx: &App,
) {
    window
        .spawn(cx, async move |cx| {
            let timer = cx.background_executor().clone();
            let started = Instant::now();
            let mut previous = start;
            loop {
                timer.timer(Duration::from_millis(16)).await;
                let elapsed = (started.elapsed().as_secs_f32() / 0.18).min(1.);
                let next = start + (target - start) * EASE_SETTLE.sample(elapsed);
                let moved = cx
                    .update(|window, _| {
                        if (scroll.offset().y - previous).abs() > px(1.) {
                            return false;
                        }
                        scroll.set_offset(point(scroll.offset().x, next));
                        window.refresh();
                        true
                    })
                    .unwrap_or(false);
                if !moved || elapsed == 1. {
                    break;
                }
                previous = next;
            }
        })
        .detach();
}

fn back_section(
    reply: &Value,
    palette: &ThemePalette,
    state: &MessageState,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let back = reply["back"]
        .as_str()
        .map(|s| {
            s.trim()
                .trim_start_matches("<TARGET_TEXT>")
                .trim_end_matches("</TARGET_TEXT>")
                .trim()
        })
        .filter(|text| !text.is_empty());
    let error = reply["backError"].as_str();
    let source = reply["detectedLanguage"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| reply["source"].as_str())
        .unwrap_or(AUTO_SOURCE);
    let back_lang = if source == AUTO_SOURCE {
        "日本語"
    } else {
        source
    };

    let mut section = div()
        .relative()
        .flex()
        .flex_col()
        .gap(px(10.))
        .px(px(18.))
        .pt(px(12.))
        .pb(px(14.))
        .border_t_1()
        .border_color(rgba_alpha(palette.foreground, 0.10))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .self_start()
                .px(px(8.))
                .py(px(2.))
                .rounded(px(6.))
                .bg(rgba_alpha(palette.primary, 0.15))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(palette.primary.rgb()))
                .child(icon(I::ArrowsLeftRight, 12.))
                .child(ui_text!(
                    "messages.translation.translation_card.back_translation"
                )),
        );

    if state.back_busy {
        section = section.child(back_loader(palette, state.id, cx));
    } else if let Some(text) = back {
        let copy_btn = copy_button(
            SharedString::from(format!("back-copy-{}", state.id)),
            text.to_owned(),
            palette,
            window,
            cx,
        );
        let speak_slot = format!("{}-back", state.id);
        let speak_btn = speak_button(
            SharedString::from(format!("back-speak-{}", state.id)),
            speak_slot.clone(),
            text.to_owned(),
            back_lang.to_owned(),
            palette,
            state,
        );
        let mut result = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(px(14.))
            .line_height(px(24.))
            .child(SelectableText::new(
                SharedString::from(format!("back-{}", state.id)),
                text.to_owned(),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .text_color(rgb(palette.muted_foreground.rgb()))
                    .child(copy_btn)
                    .child(speak_btn),
            );
        if let Some(check) = reply["check"].as_object() {
            result = result.child(back_check(check, palette));
        }
        section = section.child(result);
    } else if let Some(message) = error {
        let destructive: Hsla = rgb(palette.destructive.rgb()).into();
        let mut alert = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(Hsla {
                a: 0.4,
                ..destructive
            })
            .bg(Hsla {
                a: 0.1,
                ..destructive
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(destructive)
                    .child(icon_weighted(I::WarningCircle, 20., PhosphorWeight::Fill))
                    .child(ui_text!(
                        "messages.translation.back_section.back_translation_error"
                    )),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(rgb(palette.foreground.rgb()))
                    .child(message.to_owned()),
            );
        if state.back_retriable {
            let actions = state.actions.clone();
            alert = alert.child(
                div().child(
                    mumo_button(
                        SharedString::from(format!("back-retry-{}", state.id)),
                        ButtonVariant::Outline,
                        ButtonSize::Sm,
                        palette,
                    )
                    .child(icon(I::ArrowClockwise, 15.))
                    .child(ui_text!("common.retry"))
                    .on_click(move |_, window, cx| actions(CardAction::RetryBack, window, cx)),
                ),
            );
        }
        section = section.child(alert);
    }
    section
}

fn back_check(check: &serde_json::Map<String, Value>, palette: &ThemePalette) -> Div {
    let (status, glyph, label) = match check.get("verdict").and_then(Value::as_str) {
        Some("ok") => (
            palette.status.good,
            I::CheckCircle,
            ui_text!("messages.translation.back_check.label"),
        ),
        Some("caution") => (
            palette.status.warn,
            I::Warning,
            ui_text!("messages.translation.back_check.label_2"),
        ),
        _ => (
            palette.status.bad,
            I::XCircle,
            ui_text!("messages.translation.back_check.label_3"),
        ),
    };
    let (color, tint) = status_tint(status);
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .p(px(12.))
        .rounded(px(12.))
        .border_1()
        .border_color(Hsla { a: 0.4, ..color })
        .bg(tint)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(icon_weighted(glyph, 20., PhosphorWeight::Fill))
                .child(label),
        )
        .children(
            check
                .get("points")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|point| {
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .text_size(px(14.))
                        .line_height(px(24.))
                        .child(div().text_color(rgb(palette.primary.rgb())).child("•"))
                        .child(
                            div()
                                .min_w_0()
                                .child(point.as_str().unwrap_or_default().to_owned()),
                        )
                }),
        )
}

fn back_loader(palette: &ThemePalette, key: &str, cx: &App) -> AnyElement {
    // Reserve the largest dot size so pulsing never changes the card's layout.
    let dot = |size: f32, color: Hsla| {
        div()
            .size(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .child(div().size(px(size)).rounded_full().bg(color))
    };
    let base = mumo_core::theme::Oklch::from_color(palette.foreground);
    let accent = mumo_core::theme::Oklch::from_color(palette.primary);
    let row = || {
        div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .py(px(12.))
    };
    let dots = move |mut row: Div, delta: f32| {
        for (offset, _) in [(1. / 3., 0), (0., 1), (2. / 3., 2)] {
            let phase = (delta + offset) % 1.0;
            let linear = if phase < 0.1 {
                phase / 0.1
            } else if phase <= 0.3 {
                1.0
            } else if phase < 0.4 {
                1.0 - (phase - 0.3) / 0.1
            } else {
                0.0
            };
            let factor = linear * linear * (3. - 2. * linear);
            let size = 8. + 2. * factor;
            let color = mumo_core::theme::Oklch {
                l: base.l + (accent.l - base.l) * f64::from(factor),
                c: base.c + (accent.c - base.c) * f64::from(factor),
                h: base.h + (accent.h - base.h) * f64::from(factor),
            }
            .to_color();
            row = row.child(dot(size, rgb(color.rgb()).into()));
        }
        row
    };
    if cx.reduce_motion() {
        let dim = Hsla {
            a: 0.25,
            ..rgb(palette.foreground.rgb()).into()
        };
        return row()
            .children((0..3).map(|_| dot(8., dim)))
            .into_any_element();
    }
    row()
        .with_animation(
            SharedString::from(format!("back-loader-{key}")),
            Animation::new(Duration::from_millis(1500)).repeat_synced(),
            dots,
        )
        .into_any_element()
}

pub(super) fn status_tint(status: StatusColor) -> (Hsla, Hsla) {
    let color: Hsla = rgb(status.color.rgb()).into();
    (
        color,
        Hsla {
            a: status.background_alpha,
            ..color
        },
    )
}
