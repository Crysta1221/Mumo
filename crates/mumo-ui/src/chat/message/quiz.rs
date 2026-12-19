use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};

use super::{CardAction, QuizState};
use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon, icon_weighted, spinning_svg},
    components::{ButtonSize, ButtonVariant, mumo_button, result_card},
};
use gpui_kit::{
    AnyElement, App, Div, Focusable as _, FontWeight, HighlightStyle, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, SharedString, StatefulInteractiveElement as _,
    Styled, UnderlineStyle,
    base::{Button, SelectableText, input::Input},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    quiz::{Quiz, QuizAttempt, QuizQuestion, QuizResponse, QuizVerdict},
    storage::reply::QuizReply,
    theme::ThemePalette,
};

use super::markdown::markdown_at;
use super::translation::status_tint;

const LETTERS: &str = "ABCDEF";
const DIGITS: &str = "123456";

fn feedback(id: String, content: Option<Div>) -> Div {
    let open = content.is_some();
    // Keep reveal state mounted without reserving a card gap while hidden.
    div()
        .when(!open, |row| row.absolute())
        .child(crate::components::reveal(
            SharedString::from(id),
            open,
            content.unwrap_or_else(div),
        ))
}

fn answer_frame(border: Hsla, background: Hsla) -> Div {
    div()
        .min_w_0()
        .px(px(16.))
        .py(px(11.))
        .rounded(px(12.))
        .border_1()
        .border_color(border)
        .bg(background)
        .text_role(TextRole::Body)
}

fn grading_row(answer: &str, palette: &ThemePalette, cx: &App) -> Div {
    let accent = rgb(palette.primary.rgb());
    let indicator = if cx.reduce_motion() {
        icon(I::CircleNotch, 16.).into_any_element()
    } else {
        spinning_svg("circle-notch", 16., 900, accent.into()).into_any_element()
    };
    answer_frame(
        crate::motion::rgba_alpha(palette.primary, 0.42),
        crate::motion::rgba_alpha(palette.primary, 0.08),
    )
    .flex()
    .flex_wrap()
    .items_center()
    .justify_between()
    .gap(px(8.))
    .child(
        div()
            .min_w_0()
            .text_color(rgb(palette.secondary_foreground.rgb()))
            .child(answer.to_owned()),
    )
    .child(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_role(TextRole::Secondary)
            .text_color(accent)
            .child(indicator)
            .child(ui_text!("messages.quiz.grading")),
    )
}

pub(super) fn quiz_card(
    reply: QuizReply<'_>,
    palette: &ThemePalette,
    state: &QuizState<'_>,
    message: &super::MessageState,
    cx: &App,
) -> AnyElement {
    let key = state.key.as_str();
    let quiz = state.quiz;
    let attempt = quiz.and_then(|quiz| quiz.attempt.as_ref());
    let superseded = quiz.is_some_and(|quiz| quiz.superseded);
    let locked = attempt.is_some() || superseded || state.grading_answer.is_some();
    let can_hint = !locked && quiz.is_some_and(|quiz| quiz.hint.is_some() && !quiz.hint_shown);
    let question = quiz.map(|quiz| &quiz.question);
    let actions = state.actions.clone();

    let topic = reply.topic().unwrap_or("");
    let tab = div()
        .flex()
        .items_center()
        .min_w_0()
        .gap(px(6.))
        .child(icon(I::Question, 14.))
        .child(ui_text!("messages.quiz.title"))
        .when(!topic.is_empty(), |row| {
            row.child(div().w(px(1.)).h(px(12.)).bg(crate::motion::rgba_alpha(
                palette.secondary_foreground,
                0.25,
            )))
            .child(div().min_w_0().truncate().child(topic.to_owned()))
        });
    let mut card = div().flex().flex_col().min_w_0().gap(px(9.)).p(px(16.));

    let attempt_choice = match (attempt, question) {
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
    let blank = match (question, picked) {
        (Some(QuizQuestion::Choice { choices, .. }), Some(index)) => {
            choices.get(index).cloned().unwrap_or_default()
        }
        _ => String::new(),
    };
    card = card.child(quiz_prompt(
        quiz,
        &blank,
        key,
        palette,
        message.selection_order,
    ));

    match question {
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
                    .accessibility_label(label.clone())
                    .aria_selected(state == "picked")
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
                            .text_role(TextRole::Label)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(SharedString::from(
                                LETTERS
                                    .get(index..=index)
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| (index + 1).to_string()),
                            )),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_role(TextRole::Body)
                            .child(label.clone()),
                    )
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
            if let Some(attempt) = attempt {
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
                card = card.child(answer_frame(color, tint).text_color(color).child(text));
            } else if let Some(answer) = state.grading_answer {
                card = card.child(grading_row(answer, palette, cx));
            } else if let Some(input) = &state.input {
                let actions = actions.clone();
                let disabled = input.read(cx).value().trim().is_empty();
                let row = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(Input::new(input)))
                    .when(!locked, |row| {
                        row.child(
                            mumo_button(
                                SharedString::from(format!("{key}-submit")),
                                ButtonVariant::Default,
                                ButtonSize::IconSm,
                                palette,
                            )
                            .accessibility_label(ui_text!("messages.quiz.submit"))
                            .disabled(disabled)
                            .when(disabled, |button| button.opacity(0.5))
                            .child(icon(I::ArrowUp, 16.))
                            .on_click(move |_, window, cx| {
                                actions(CardAction::QuizSubmit, window, cx)
                            }),
                        )
                    });
                let focus = input.read(cx).focus_handle(cx);
                card = card.child(
                    crate::components::input::input_shell(palette, row)
                        .pr(px(5.))
                        .py(px(5.))
                        .id(SharedString::from(format!("{key}-answer")))
                        .on_click(move |_, window, cx| {
                            // Keep the card's click handler from taking focus back.
                            cx.stop_propagation();
                            window.focus(&focus, cx);
                        }),
                );
            }
        }
        None => {}
    }

    let hint = quiz
        .filter(|quiz| quiz.hint_shown)
        .and_then(|quiz| quiz.hint.as_ref())
        .map(|hint| {
            let (color, tint) = status_tint(palette.status.warn);
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(12.))
                .bg(tint)
                .text_color(color)
                .text_role(TextRole::UiBody)
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .h(px(TextRole::UiBody.line_height()))
                        .items_center()
                        .child(icon(I::Lightbulb, 16.)),
                )
                .child(div().min_w_0().child(SharedString::from(hint.clone())))
        });
    card = card.child(feedback(format!("{key}-hint-reveal"), hint));
    let result_id = format!("{key}-result-reveal");

    let body = if superseded {
        card.child(
            div()
                .pt(px(3.))
                .text_role(TextRole::Label)
                .text_color(rgb(palette.muted_foreground.rgb()))
                .child(ui_text!("messages.quiz.hint_regenerated")),
        )
    } else if let Some(attempt) = attempt {
        let result = quiz_result(
            attempt,
            question,
            palette,
            markdown_at(
                &quiz.map(Quiz::explanation_markdown).unwrap_or_default(),
                Some(message.into()),
                palette,
                message.scheme,
                message.selection_order + 1,
            ),
        );
        let actions = actions.clone();
        let ask = actions.clone();
        let next_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .pt(px(3.))
            .child(
                mumo_button(
                    SharedString::from(format!("{key}-ask")),
                    ButtonVariant::Ghost,
                    ButtonSize::Default,
                    palette,
                )
                .accessibility_label(ui_text!("messages.quiz.ask"))
                .child(icon(I::ChatCircleDots, 16.))
                .child(ui_text!("messages.quiz.ask"))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    ask(CardAction::QuizAsk, window, cx);
                }),
            )
            .child(
                mumo_button(
                    SharedString::from(format!("{key}-next")),
                    ButtonVariant::Default,
                    ButtonSize::Default,
                    palette,
                )
                .font_weight(FontWeight::SEMIBOLD)
                .accessibility_label(ui_text!("messages.quiz.next_question"))
                .child(ui_text!("messages.quiz.next_question"))
                .child(icon(I::ArrowRight, 15.))
                .on_click(move |_, window, cx| actions(CardAction::QuizNext, window, cx)),
            );
        card.child(feedback(result_id, Some(result)))
            .child(next_row)
    } else {
        card = card.child(feedback(result_id, None));
        let choice = matches!(question, Some(QuizQuestion::Choice { .. }));
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .pt(px(3.));
        let action_size = ButtonSize::Sm;
        if can_hint {
            let actions = actions.clone();
            row = row.child(
                mumo_button(
                    SharedString::from(format!("{key}-hint")),
                    if choice {
                        ButtonVariant::Outline
                    } else {
                        ButtonVariant::Ghost
                    },
                    action_size,
                    palette,
                )
                .child(icon(I::Lightbulb, 16.))
                .text_label(ui_text!("messages.quiz.hint"))
                .on_click(move |_, window, cx| actions(CardAction::QuizHint, window, cx)),
            );
        } else {
            row = row.child(div());
        }
        if choice {
            let can_submit = state.picked.is_some();
            let actions = actions.clone();
            row = row.child(
                mumo_button(
                    SharedString::from(format!("{key}-submit")),
                    ButtonVariant::Default,
                    action_size,
                    palette,
                )
                .disabled(!can_submit)
                .text_label(ui_text!("messages.quiz.submit"))
                .on_click(move |_, window, cx| actions(CardAction::QuizSubmit, window, cx)),
            );
        }
        card.when(choice || can_hint, |card| card.child(row))
    };
    div()
        .id(SharedString::from(format!("{key}-quiz")))
        .w_full()
        .min_w_0()
        .child(result_card(palette, body).tab(tab))
        .track_focus(&state.focus)
        .on_click({
            let focus = state.focus.clone();
            move |_, window, cx| window.focus(&focus, cx)
        })
        .on_key_down({
            let actions = actions.clone();
            let choice_count = match question {
                Some(QuizQuestion::Choice { choices, .. }) => Some(choices.len()),
                _ => None,
            };
            let input = state.input.clone();
            move |event: &KeyDownEvent, window, cx| {
                if locked {
                    return;
                }
                let key = event.keystroke.key.clone();
                let modifiers = event.keystroke.modifiers;
                let in_input = input.as_ref().is_some_and(|input| {
                    input.read(cx).focus_handle(cx).contains_focused(window, cx)
                });
                if in_input {
                    return;
                }
                if key == "enter" && modifiers.control {
                    actions(CardAction::QuizSubmit, window, cx);
                    window.prevent_default();
                    return;
                }
                if modifiers.control
                    || modifiers.alt
                    || modifiers.platform
                    || key.chars().count() != 1
                {
                    return;
                }
                let upper = key.to_ascii_uppercase();
                if let Some(choice_count) = choice_count {
                    let index = LETTERS
                        .find(upper.as_str())
                        .or_else(|| DIGITS.find(upper.as_str()));
                    if let Some(index) = index.filter(|index| *index < choice_count) {
                        actions(CardAction::QuizPick(index), window, cx);
                        window.prevent_default();
                        cx.stop_propagation();
                        return;
                    }
                }
                if upper == "H" && can_hint {
                    actions(CardAction::QuizHint, window, cx);
                    cx.stop_propagation();
                    window.prevent_default();
                }
            }
        })
        .into_any_element()
}

fn quiz_prompt(
    quiz: Option<&Quiz>,
    blank: &str,
    key: &str,
    palette: &ThemePalette,
    order: u64,
) -> Div {
    let prompt = quiz.map_or("", |quiz| match quiz.question {
        QuizQuestion::Fill { .. } => mumo_core::quiz::without_word_count(&quiz.prompt),
        _ => quiz.prompt.as_str(),
    });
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
    quiz_prompt_text(
        SelectableText::new(SharedString::from(format!("{key}-prompt")), text)
            .document_order(order)
            .highlights(styles),
    )
}

pub(crate) fn quiz_prompt_text(content: impl IntoElement) -> Div {
    div()
        .min_w_0()
        .text_role(TextRole::QuizPrompt)
        .child(content)
}

pub(crate) fn quiz_result(
    attempt: &QuizAttempt,
    question: Option<&QuizQuestion>,
    palette: &ThemePalette,
    explanation: Div,
) -> Div {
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
        .and_then(QuizQuestion::answer_text)
        .unwrap_or_default();
    let prefix = match question {
        Some(QuizQuestion::Choice { answer, .. }) if *answer < LETTERS.len() => {
            format!("{}：", &LETTERS[*answer..=*answer])
        }
        _ => String::new(),
    };
    let headline = match attempt.verdict {
        QuizVerdict::Correct => ui_text!("messages.quiz.correct").to_owned(),
        QuizVerdict::Near => ui_fmt!(
            "messages.quiz.one_character_off",
            prefix = prefix,
            answer_text = answer_text
        ),
        QuizVerdict::Wrong if matches!(question, Some(QuizQuestion::Fill { .. })) => {
            ui_fmt!("messages.quiz.incorrect_example", answer_text = answer_text)
        }
        QuizVerdict::Wrong => ui_fmt!(
            "messages.quiz.incorrect",
            prefix = prefix,
            answer_text = answer_text
        ),
    };
    div()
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
                .text_role(TextRole::Lead)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(icon_weighted(glyph, 20., PhosphorWeight::Fill))
                .child(headline),
        )
        .child(explanation)
}

pub(crate) fn quiz_answers(quiz: &Quiz, palette: &ThemePalette) -> Option<Div> {
    let attempt = quiz.attempt.as_ref()?;
    let item = |value: String, correct: bool, selected: bool| {
        let accepted = correct || (selected && attempt.verdict == QuizVerdict::Correct);
        let status = if accepted {
            palette.status.good
        } else if attempt.verdict == QuizVerdict::Near {
            palette.status.warn
        } else {
            palette.status.bad
        };
        let (color, tint) = status_tint(status);
        let label = |text: &'static str| {
            div()
                .text_role(TextRole::Label)
                .font_weight(FontWeight::MEDIUM)
                .child(text)
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(10.))
            .text_color(rgb(palette.muted_foreground.rgb()))
            .when(correct || selected, |row| {
                row.bg(tint).text_color(color).child(icon(
                    if accepted { I::CheckCircle } else { I::XCircle },
                    16.,
                ))
            })
            .child(
                div()
                    .min_w_0()
                    .text_role(TextRole::Body)
                    .font_weight(FontWeight::MEDIUM)
                    .child(value),
            )
            .when(correct, |row| {
                row.child(label(ui_text!("messages.quiz.correct_answer")))
            })
            .when(selected, |row| {
                row.child(label(ui_text!("messages.quiz.your_answer")))
            })
    };
    let list = div().flex().flex_wrap().items_center().gap(px(6.));
    match (&quiz.question, &attempt.response) {
        (QuizQuestion::Choice { choices, answer }, QuizResponse::Choice(selected)) => {
            let selected = usize::try_from(*selected).ok();
            Some(
                list.children(choices.iter().enumerate().map(|(index, text)| {
                    let letter = LETTERS
                        .get(index..=index)
                        .map(str::to_owned)
                        .unwrap_or_else(|| (index + 1).to_string());
                    item(
                        format!("{letter}. {text}"),
                        index == *answer,
                        Some(index) == selected,
                    )
                })),
            )
        }
        (QuizQuestion::Fill { .. }, QuizResponse::Text(given)) => {
            let correct = quiz.question.answer_text()?;
            Some(
                list.child(item(correct.to_owned(), true, correct == given))
                    .when(correct != given, |row| {
                        row.child(item(given.clone(), false, true))
                    }),
            )
        }
        _ => None,
    }
}
