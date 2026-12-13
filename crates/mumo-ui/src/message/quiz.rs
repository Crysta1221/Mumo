use super::{CardAction, QuizState};
use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon, icon_weighted},
    components::{ButtonSize, ButtonVariant, mumo_button},
};
use gpui_kit::{
    AnyElement, App, Div, Focusable as _, FontWeight, HighlightStyle, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, SharedString, StatefulInteractiveElement as _,
    Styled, StyledText, UnderlineStyle,
    base::{Button, SelectableText, input::Input},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    quiz::{Quiz, QuizQuestion, QuizResponse, QuizVerdict},
    theme::ThemePalette,
};
use serde_json::Value;

use super::markdown::markdown_view;
use super::translation::status_tint;

const LETTERS: &str = "ABCDEF";
const DIGITS: &str = "123456";

pub(super) fn quiz_card(
    reply: &Value,
    palette: &ThemePalette,
    state: &QuizState,
    message: &super::MessageState,
    cx: &App,
) -> AnyElement {
    let key = state.key.as_str();
    let quiz = serde_json::from_value::<Quiz>(reply.clone()).ok();
    let attempt = quiz.as_ref().and_then(|quiz| quiz.attempt.clone());
    let superseded = quiz.as_ref().is_some_and(|quiz| quiz.superseded);
    let locked = attempt.is_some() || superseded;
    let can_hint = !locked
        && quiz
            .as_ref()
            .is_some_and(|quiz| quiz.hint.is_some() && !quiz.hint_shown);
    let question = quiz.as_ref().map(|quiz| quiz.question.clone());
    let actions = state.actions.clone();

    let topic = reply["topic"].as_str().unwrap_or("");
    let mut card = div()
        .id(SharedString::from(format!("{key}-quiz")))
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(9.))
        .p(px(16.))
        .rounded(px(16.))
        .border_1()
        .border_color(rgb(palette.border.rgb()))
        .bg(rgb(palette.card.rgb()))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(palette.primary.rgb()))
                .child(icon(I::Question, 14.))
                .child(ui_text!("messages.quiz.quiz_card.label"))
                .when(!topic.is_empty(), |row| {
                    row.child(
                        div()
                            .font_weight(FontWeight::NORMAL)
                            .opacity(0.7)
                            .child(SharedString::from(format!("· {topic}"))),
                    )
                }),
        );

    let attempt_choice = match (&attempt, &question) {
        (Some(attempt), Some(QuizQuestion::Choice { .. })) => match attempt.response {
            QuizResponse::Choice(index) => usize::try_from(index).ok(),
            QuizResponse::Text(_) => None,
        },
        _ => None,
    };
    let picked = if attempt.is_some() {
        attempt_choice
    } else {
        state.picked
    };
    let blank = match (&question, picked) {
        (Some(QuizQuestion::Choice { choices, .. }), Some(index)) => {
            choices.get(index).cloned().unwrap_or_default()
        }
        _ => String::new(),
    };
    card = card.child(quiz_prompt(quiz.as_ref(), &blank, key, palette));

    match &question {
        Some(QuizQuestion::Choice { choices, answer }) => {
            let mut list = div().flex().flex_col().gap(px(8.));
            for (index, label) in choices.iter().enumerate() {
                let state = if attempt.is_some() {
                    if *answer == index {
                        "right"
                    } else if attempt_choice == Some(index) {
                        "wrong"
                    } else {
                        "idle"
                    }
                } else if state.picked == Some(index) {
                    "picked"
                } else {
                    "idle"
                };
                let (border, text) = match state {
                    "right" => {
                        let (color, _) = status_tint(palette.status.good);
                        (color, color)
                    }
                    "wrong" => {
                        let (color, _) = status_tint(palette.status.bad);
                        (color, color)
                    }
                    "picked" => {
                        let primary: Hsla = rgb(palette.primary.rgb()).into();
                        (primary, rgb(palette.accent_foreground.rgb()).into())
                    }
                    _ => (
                        rgb(palette.border.rgb()).into(),
                        rgb(palette.foreground.rgb()).into(),
                    ),
                };
                let mut button = Button::new(SharedString::from(format!("{key}-choice-{index}")))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .w_full()
                    .min_h(px(44.))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(16.))
                    .border_1()
                    .border_color(border)
                    .text_color(text)
                    .text_size(px(15.))
                    .disabled(locked)
                    .child(
                        div()
                            .w(px(28.))
                            .h(px(28.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(Hsla { a: 0.4, ..text })
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(SharedString::from(LETTERS[index..=index].to_owned())),
                    )
                    .child(div().min_w_0().flex_1().child(label.clone()))
                    .when(state == "right", |button| {
                        button.child(icon_weighted(I::CheckCircle, 20., PhosphorWeight::Fill))
                    })
                    .when(state == "wrong", |button| {
                        button.child(icon_weighted(I::XCircle, 20., PhosphorWeight::Fill))
                    })
                    .when(state == "idle" && attempt.is_some(), |button| {
                        button.opacity(0.55)
                    })
                    .when(state == "idle" && !locked, |button| {
                        button
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(palette.muted.rgb())))
                    })
                    .when(state == "picked", |button| {
                        button.bg(rgb(palette.accent.rgb()))
                    });
                if !locked {
                    let actions = actions.clone();
                    button = button.on_click(move |_, window, cx| {
                        actions(CardAction::QuizPick(index), window, cx)
                    });
                }
                list = list.child(button);
            }
            card = card.child(list);
        }
        Some(QuizQuestion::Fill { .. }) => {
            if let (Some(attempt), true) = (&attempt, locked) {
                let status = match attempt.verdict {
                    QuizVerdict::Correct => palette.status.good,
                    QuizVerdict::Near => palette.status.warn,
                    QuizVerdict::Wrong => palette.status.bad,
                };
                let (color, tint) = status_tint(status);
                let text = match &attempt.response {
                    QuizResponse::Text(text) => text.clone(),
                    QuizResponse::Choice(index) => index.to_string(),
                };
                card = card.child(
                    div()
                        .px(px(16.))
                        .py(px(11.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(color)
                        .bg(tint)
                        .text_size(px(16.))
                        .text_color(color)
                        .child(text),
                );
            } else if let Some(input) = &state.input {
                card = card.child(Input::new(input));
            }
        }
        None => {}
    }

    if let Some(hint) = quiz
        .as_ref()
        .and_then(|quiz| quiz.hint.as_ref())
        .filter(|_| quiz.as_ref().is_some_and(|quiz| quiz.hint_shown))
    {
        let (color, tint) = status_tint(palette.status.warn);
        card = card.child(
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(12.))
                .bg(tint)
                .text_color(color)
                .text_size(px(14.))
                .line_height(px(22.))
                .child(icon(I::Lightbulb, 16.))
                .child(div().min_w_0().child(SharedString::from(hint.clone()))),
        );
    }

    if superseded {
        card.child(
            div()
                .pt(px(3.))
                .text_size(px(12.))
                .text_color(rgb(palette.muted_foreground.rgb()))
                .child(ui_text!("messages.quiz.quiz_card.done")),
        )
    } else if let Some(attempt) = attempt {
        let (color, tint) = status_tint(match attempt.verdict {
            QuizVerdict::Correct => palette.status.good,
            QuizVerdict::Near => palette.status.warn,
            QuizVerdict::Wrong => palette.status.bad,
        });
        let glyph = match attempt.verdict {
            QuizVerdict::Correct => I::CheckCircle,
            QuizVerdict::Near => I::WarningCircle,
            QuizVerdict::Wrong => I::XCircle,
        };
        let answer_text = question
            .as_ref()
            .and_then(|question| question.answer_text())
            .unwrap_or_default();
        let prefix = match &question {
            Some(QuizQuestion::Choice { answer, .. }) if *answer < LETTERS.len() => {
                format!("{}：", &LETTERS[*answer..=*answer])
            }
            _ => String::new(),
        };
        let headline = match attempt.verdict {
            QuizVerdict::Correct => ui_text!("messages.quiz.quiz_card.label_2").to_owned(),
            QuizVerdict::Near => ui_fmt!("messages.quiz.quiz_card.label_3",
                prefix = prefix,
                answer_text = answer_text
            ),
            QuizVerdict::Wrong => ui_fmt!("messages.quiz.quiz_card.label_4",
                prefix = prefix,
                answer_text = answer_text
            ),
        };
        let result = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(14.))
            .py(px(12.))
            .rounded(px(12.))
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
                    .child(headline),
            )
            .child(markdown_view(
                &quiz
                    .as_ref()
                    .map(|quiz| quiz.explain.clone())
                    .unwrap_or_default(),
                Some(message),
                palette,
                message.scheme,
            ));
        let actions = actions.clone();
        let next_row = div().flex().justify_end().pt(px(3.)).child(
            mumo_button(
                SharedString::from(format!("{key}-next")),
                ButtonVariant::Outline,
                ButtonSize::Sm,
                palette,
            )
            .child(ui_text!("messages.quiz.quiz_card.label_5"))
            .child(icon(I::ArrowRight, 15.))
            .on_click(move |_, window, cx| actions(CardAction::QuizNext, window, cx)),
        );
        card.child(result).child(next_row)
    } else {
        let value_empty = state
            .input
            .as_ref()
            .map(|input| input.read(cx).value().trim().is_empty())
            .unwrap_or(true);
        let can_submit = match &question {
            Some(QuizQuestion::Choice { .. }) => state.picked.is_some(),
            Some(QuizQuestion::Fill { .. }) => state.input.is_some() && !value_empty,
            None => false,
        };
        let mut row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .pt(px(3.));
        if can_hint {
            let actions = actions.clone();
            row = row.child(
                mumo_button(
                    SharedString::from(format!("{key}-hint")),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    palette,
                )
                .child(icon(I::Lightbulb, 16.))
                .child(ui_text!("messages.quiz.quiz_card.label_6"))
                .on_click(move |_, window, cx| actions(CardAction::QuizHint, window, cx)),
            );
        } else {
            row = row.child(div());
        }
        let actions = actions.clone();
        row = row.child(
            mumo_button(
                SharedString::from(format!("{key}-submit")),
                if can_submit {
                    ButtonVariant::Default
                } else {
                    ButtonVariant::Secondary
                },
                ButtonSize::Sm,
                palette,
            )
            .disabled(!can_submit)
            .child(ui_text!("messages.quiz.quiz_card.label_7"))
            .on_click(move |_, window, cx| actions(CardAction::QuizSubmit, window, cx)),
        );
        card.child(row)
    }
    .track_focus(&state.focus)
    .on_click({
        let focus = state.focus.clone();
        move |_, window, cx| window.focus(&focus, cx)
    })
    .on_key_down({
        let actions = actions.clone();
        let question = question.clone();
        let input = state.input.clone();
        move |event: &KeyDownEvent, window, cx| {
            if locked {
                return;
            }
            let key = event.keystroke.key.clone();
            let modifiers = event.keystroke.modifiers;
            let in_input = input
                .as_ref()
                .is_some_and(|input| input.read(cx).focus_handle(cx).contains_focused(window, cx));
            if in_input {
                return;
            }
            if key == "enter" && modifiers.control {
                actions(CardAction::QuizSubmit, window, cx);
                window.prevent_default();
                return;
            }
            if modifiers.control || modifiers.alt || modifiers.platform || key.chars().count() != 1
            {
                return;
            }
            let upper = key.to_ascii_uppercase();
            if let Some(QuizQuestion::Choice { choices, .. }) = &question {
                let index = LETTERS
                    .find(upper.as_str())
                    .or_else(|| DIGITS.find(upper.as_str()));
                if let Some(index) = index.filter(|index| *index < choices.len()) {
                    actions(CardAction::QuizPick(index), window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
                return;
            }
            if upper == "H" && can_hint {
                actions(CardAction::QuizHint, window, cx);
                window.prevent_default();
            }
        }
    })
    .into_any_element()
}

fn quiz_prompt(quiz: Option<&Quiz>, blank: &str, key: &str, palette: &ThemePalette) -> Div {
    let prompt = quiz.map_or("", |quiz| quiz.prompt.as_str());
    let verdict = quiz
        .and_then(|quiz| quiz.attempt.as_ref())
        .map(|attempt| attempt.verdict);
    let parts: Vec<&str> = prompt.split("____").collect();
    let mut text = String::new();
    let mut styles = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        text.push_str(part);
        if index + 1 == parts.len() {
            continue;
        }
        let shown = if blank.is_empty() { "　　　" } else { blank };
        let color: Hsla = if blank.is_empty() {
            rgb(palette.muted_foreground.rgb()).into()
        } else {
            match verdict {
                Some(QuizVerdict::Correct) => rgb(palette.status.good.color.rgb()).into(),
                Some(_) => rgb(palette.status.bad.color.rgb()).into(),
                None => rgb(palette.primary.rgb()).into(),
            }
        };
        let start = text.len();
        text.push_str(shown);
        styles.push((
            start..text.len(),
            HighlightStyle {
                color: Some(color),
                underline: Some(UnderlineStyle {
                    color: Some(color),
                    thickness: px(2.),
                    wavy: false,
                }),
                ..HighlightStyle::default()
            },
        ));
    }
    let content = if styles.is_empty() {
        SelectableText::new(SharedString::from(format!("{key}-prompt")), text).into_any_element()
    } else {
        StyledText::new(text)
            .with_highlights(styles)
            .into_any_element()
    };
    div()
        .min_w_0()
        .text_size(px(17.))
        .line_height(px(30.))
        .child(content)
}

pub fn quiz_history_text(reply: &Value) -> Option<String> {
    serde_json::from_value::<Quiz>(reply.clone())
        .ok()
        .map(|quiz| quiz.history_text())
}
