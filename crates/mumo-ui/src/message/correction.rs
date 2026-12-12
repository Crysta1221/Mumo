use super::{CardAction, MessageState, copy_button, speak_button};
use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{ButtonSize, ButtonVariant, keyed_id, mumo_button, result_card, with_tooltip},
    diff::{Segment, SegmentKind, compute_word_diff},
    motion::{EASE_SETTLE, PresenceState, PresenceTiming, Transition, entrance, rgba_alpha},
};
use gpui_kit::{
    AnyElement, App, FontWeight, HighlightStyle, Hsla, IntoElement, ParentElement, PathBuilder,
    SharedString, StrikethroughStyle, Styled, StyledText, Window, base::SelectableText, canvas,
    div, point, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{harness::types::QuoteInput, theme::ThemePalette};
use serde_json::Value;
use std::time::{Duration, Instant};

use gpui_kit::{RenderOnce, TextRun, relative};
use unicode_segmentation::UnicodeSegmentation;

use crate::motion::mix_color_oklch;

const AXIS_MAX_SCORE: u64 = 4;

struct CorrectionCard {
    tab: String,
    sub: Option<String>,
    clean_text: String,
    segments: Vec<Segment>,
    notes: Vec<Value>,
}

struct CorrectionData {
    level_label: String,
    verdict: String,
    axes: Vec<Value>,
    feedback: Vec<Value>,
    cards: Vec<CorrectionCard>,
}

fn correction_data(reply: &Value) -> Option<CorrectionData> {
    if let Some(before) = reply["before"].as_str() {
        let removed = reply["removed"].as_str().unwrap_or_default();
        let added = reply["added"].as_str().unwrap_or_default();
        let after = reply["after"].as_str().unwrap_or_default();
        let source = format!("{before}{removed}{after}");
        let clean = format!("{before}{added}{after}");
        return Some(CorrectionData {
            level_label: ui_text!("messages.correction.correction_data.history").into(),
            verdict: reply["note"].as_str().unwrap_or_default().into(),
            axes: Vec::new(),
            feedback: Vec::new(),
            cards: vec![CorrectionCard {
                tab: ui_text!("messages.correction.revision").into(),
                sub: None,
                clean_text: clean.clone(),
                segments: compute_word_diff(&source, &clean),
                notes: Vec::new(),
            }],
        });
    }
    let cards = reply["cards"]
        .as_array()?
        .iter()
        .map(|card| {
            let segments = if let Some(list) = card["segments"].as_array() {
                list.iter()
                    .filter_map(|segment| {
                        let kind = match segment["type"].as_str()? {
                            "equal" => SegmentKind::Equal,
                            "del" => SegmentKind::Del,
                            _ => SegmentKind::Ins,
                        };
                        Some(Segment {
                            kind,
                            text: segment["text"].as_str()?.to_owned(),
                        })
                    })
                    .collect()
            } else {
                compute_word_diff(
                    reply["sourceText"].as_str().unwrap_or_default(),
                    card["cleanText"].as_str().unwrap_or_default(),
                )
            };
            CorrectionCard {
                tab: card["tab"].as_str().unwrap_or_default().into(),
                sub: card["sub"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                clean_text: card["cleanText"].as_str().unwrap_or_default().into(),
                segments,
                notes: card["notes"].as_array().cloned().unwrap_or_default(),
            }
        })
        .collect();
    Some(CorrectionData {
        level_label: reply["levelLabel"]
            .as_str()
            .unwrap_or(ui_text!("messages.correction.correction_data.label"))
            .into(),
        verdict: reply["verdict"].as_str().unwrap_or_default().into(),
        axes: reply["axes"].as_array().cloned().unwrap_or_default(),
        feedback: reply["feedback"].as_array().cloned().unwrap_or_default(),
        cards,
    })
}

fn mark_glyph(mark: &str, size_px: f32, palette: &ThemePalette) -> AnyElement {
    let status = match mark {
        "bad" => palette.status.bad,
        "warn" => palette.status.warn,
        _ => palette.status.good,
    };
    let color: Hsla = rgb(status.color.rgb()).into();
    let kind = if mark == "bad" {
        2u8
    } else if mark == "warn" {
        1u8
    } else {
        0u8
    };
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let s = f32::from(bounds.size.width.min(bounds.size.height));
            let r = s * 0.35;
            let stroke = (s * 0.11).clamp(1.6, 2.6);
            match kind {
                0 => {
                    // Circle: 〇
                    let mut b = PathBuilder::stroke(px(stroke));
                    let pts: Vec<_> = (0..=24)
                        .map(|i| {
                            let a = (i as f32 / 24.0) * std::f32::consts::TAU;
                            point(px(cx_p + r * a.cos()), px(cy_p + r * a.sin()))
                        })
                        .collect();
                    b.move_to(pts[0]);
                    for p in &pts[1..] {
                        b.line_to(*p);
                    }
                    b.close();
                    if let Ok(path) = b.build() {
                        window.paint_path(path, color);
                    }
                }
                1 => {
                    // Triangle: ▲
                    let mut b = PathBuilder::stroke(px(stroke));
                    let top = point(px(cx_p), px(cy_p - r * 0.92));
                    let right = point(px(cx_p + r), px(cy_p + r * 0.85));
                    let left = point(px(cx_p - r), px(cy_p + r * 0.85));
                    b.move_to(top);
                    b.line_to(right);
                    b.line_to(left);
                    b.close();
                    if let Ok(path) = b.build() {
                        window.paint_path(path, color);
                    }
                }
                _ => {
                    // Cross: ×
                    let d = r * 0.85;
                    let mut b1 = PathBuilder::stroke(px(stroke));
                    b1.move_to(point(px(cx_p - d), px(cy_p - d)));
                    b1.line_to(point(px(cx_p + d), px(cy_p + d)));
                    if let Ok(path) = b1.build() {
                        window.paint_path(path, color);
                    }
                    let mut b2 = PathBuilder::stroke(px(stroke));
                    b2.move_to(point(px(cx_p + d), px(cy_p - d)));
                    b2.line_to(point(px(cx_p - d), px(cy_p + d)));
                    if let Ok(path) = b2.build() {
                        window.paint_path(path, color);
                    }
                }
            }
        },
    )
    .w(px(size_px))
    .h(px(size_px))
    .flex_shrink_0()
    .into_any_element()
}

pub(super) fn correction_view(
    reply: &Value,
    palette: &ThemePalette,
    state: &MessageState,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(data) = correction_data(reply) else {
        return div().into_any_element();
    };

    let now = Instant::now();
    let summary_body = div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(12.))
                .gap_y(px(8.))
                .px(px(18.))
                .pt(px(14.))
                .pb(px(12.))
                .child(
                    div()
                        .rounded_full()
                        .flex_shrink_0()
                        .line_height(px(16.))
                        .px(px(10.))
                        .py(px(2.))
                        .bg(rgba_alpha(palette.primary, 0.12))
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(palette.primary.rgb()))
                        .child(data.level_label.clone()),
                )
                .child(
                    div()
                        .min_w_0()
                        .max_w_full()
                        .text_size(px(15.))
                        .line_height(px(20.625))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(data.verdict.clone()),
                ),
        )
        .when(!data.axes.is_empty(), |box_el| {
            box_el.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(14.))
                    .gap_y(px(10.))
                    .px(px(18.))
                    .pb(px(14.))
                    .children(data.axes.chunks(2).enumerate().map(|(pair, axes)| {
                        div()
                            .flex()
                            .flex_1()
                            .min_w(px(231.))
                            .max_w_full()
                            .gap(px(14.))
                            .children(axes.iter().enumerate().map(|(column, axis)| {
                                let axis_idx = pair * 2 + column;
                                let score = axis["score"]
                                    .as_f64()
                                    .unwrap_or(0.)
                                    .round()
                                    .clamp(0., AXIS_MAX_SCORE as f64)
                                    as u64;
                                let mark = axis["mark"].as_str().unwrap_or("good");
                                let status = match mark {
                                    "bad" => palette.status.bad,
                                    "warn" => palette.status.warn,
                                    _ => palette.status.good,
                                };
                                let name = axis["name"].as_str().unwrap_or("").to_owned();
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.))
                                            .text_size(px(12.))
                                            .line_height(px(16.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(palette.secondary_foreground.rgb()))
                                            .child(div().min_w_0().truncate().child(name))
                                            .child(mark_glyph(mark, 13.0, palette)),
                                    )
                                    .child(div().flex().gap(px(4.)).children(
                                        (0..AXIS_MAX_SCORE).map(|step| {
                                            let fill = if step < score {
                                                entrance(
                                                    state.arrived_at,
                                                    now,
                                                    Duration::from_millis(
                                                        450 + axis_idx as u64 * 160 + step * 150,
                                                    ),
                                                    Duration::from_millis(520),
                                                    EASE_SETTLE,
                                                    window,
                                                    cx,
                                                )
                                            } else {
                                                0.0
                                            };
                                            div()
                                                .flex_1()
                                                .h(px(5.))
                                                .rounded_full()
                                                .bg(rgba_alpha(palette.foreground, 0.13))
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .w(gpui_kit::relative(fill))
                                                        .rounded_full()
                                                        .bg(rgb(status.color.rgb())),
                                                )
                                        }),
                                    ))
                            }))
                    })),
            )
        })
        .when(!data.feedback.is_empty(), |box_el| {
            box_el.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(18.))
                    .pt(px(12.))
                    .pb(px(14.))
                    .border_t_1()
                    .border_color(rgba_alpha(palette.foreground, 0.10))
                    .children(data.feedback.iter().enumerate().map(|(index, fb)| {
                        let mark = fb["mark"].as_str().unwrap_or("good");
                        div()
                            .flex()
                            .items_start()
                            .gap(px(10.))
                            .text_size(px(14.))
                            .line_height(px(23.1))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .pt(px(4.))
                                    .child(mark_glyph(mark, 16., palette)),
                            )
                            .child(div().flex_1().min_w_0().child(emphasized_text(
                                format!("{}-feedback-{index}", state.id),
                                fb["lead"].as_str().unwrap_or_default(),
                                " ",
                                fb["text"].as_str().unwrap_or_default(),
                            )))
                    })),
            )
        });

    let summary_card = result_card(palette, summary_body).tab(
        div()
            .text_size(px(12.))
            .line_height(px(16.))
            .child(ui_text!("messages.correction.correction_summary")),
    );
    let mut stack = div().flex().flex_col().gap(px(12.)).child(summary_card);
    for (index, card) in data.cards.iter().enumerate() {
        stack = stack.child(rewrite_card(card, index, palette, state, window, cx));
    }
    stack.into_any_element()
}

fn emphasized_text(id: String, lead: &str, separator: &str, text: &str) -> SelectableText {
    SelectableText::new(SharedString::from(id), format!("{lead}{separator}{text}")).highlights([(
        0..lead.len(),
        HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        },
    )])
}

const REWRITE_HEIGHT_DURATION: Duration = Duration::from_millis(250);

struct RewriteMotion {
    diff: PresenceState,
    pill: PresenceState,
    height: Option<Transition<1>>,
}

fn rewrite_card(
    card: &CorrectionCard,
    index: usize,
    palette: &ThemePalette,
    state: &MessageState,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let show_diff = (state.diff_shown)(index)
        .unwrap_or_else(|| card.segments.iter().any(|s| s.kind != SegmentKind::Equal));
    let diff_id: gpui_kit::ElementId =
        SharedString::from(format!("{}-diff-{index}", state.id)).into();
    let now = Instant::now();
    let reduced = cx.reduce_motion();
    let motion = window.use_keyed_state(keyed_id("rewrite-motion", &diff_id), cx, |_, _| {
        RewriteMotion {
            diff: PresenceState::new(show_diff),
            pill: PresenceState::new(show_diff),
            height: None,
        }
    });
    let (visibility, pill, height) = motion.update(cx, |state, _| {
        let diff_timing = PresenceTiming::new(260, EASE_SETTLE);
        let pill_timing = PresenceTiming::new(200, EASE_SETTLE);
        let (visibility, diff_moving) =
            state
                .diff
                .sample_open(show_diff, now, (diff_timing, diff_timing), reduced);
        let (pill, pill_moving) =
            state
                .pill
                .sample_open(show_diff, now, (pill_timing, pill_timing), reduced);
        let height = state.height.as_ref().and_then(|height| {
            let ([height], moving) = height.sample(now, REWRITE_HEIGHT_DURATION, EASE_SETTLE);
            moving.then_some(height)
        });
        if diff_moving || pill_moving || height.is_some() {
            window.request_animation_frame();
        }
        (visibility, pill, height)
    });
    let text = div()
        .relative()
        .min_w_0()
        .flex_1()
        .text_size(px(17.))
        .line_height(px(30.))
        .when_some(height, |text, height| text.h(px(height)).overflow_hidden())
        .child(
            div()
                .relative()
                .flex_shrink_0()
                .w_full()
                .child(diff_text(&card.segments, visibility, palette))
                .child(
                    canvas(
                        move |bounds, window, cx| {
                            let next = f32::from(bounds.size.height);
                            let changed = motion.update(cx, |state, _| match &mut state.height {
                                Some(height) if !reduced => height.retarget(
                                    [next],
                                    Instant::now(),
                                    REWRITE_HEIGHT_DURATION,
                                    EASE_SETTLE,
                                ),
                                _ => {
                                    state.height = Some(Transition::new([next]));
                                    false
                                }
                            });
                            if changed {
                                window.request_animation_frame();
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                ),
        );
    let diff_seg = div()
        .relative()
        .flex()
        .gap(px(2.))
        .p(px(2.))
        .rounded_full()
        .flex_shrink_0()
        .bg(rgba_alpha(palette.background, 0.55))
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left(px(2.0 + 30.0 * (1.0 - pill)))
                .w(px(28.))
                .h(px(24.))
                .rounded_full()
                .bg(rgba_alpha(palette.primary, 0.20)),
        )
        .children(
            [
                (
                    true,
                    I::PlusMinus,
                    ui_text!("messages.correction.show_diff"),
                ),
                (
                    false,
                    I::TextAlignLeft,
                    ui_text!("messages.correction.show_clean_text"),
                ),
            ]
            .map(|(value, glyph, label)| {
                let actions = state.actions.clone();
                let id = keyed_id(if value { "diff-show" } else { "diff-hide" }, &diff_id);
                with_tooltip(
                    mumo_button(
                        id.clone(),
                        ButtonVariant::Ghost,
                        ButtonSize::IconXs,
                        palette,
                    )
                    .w(px(28.))
                    .accessibility_label(label)
                    .text_color(rgb(if show_diff == value {
                        palette.primary
                    } else {
                        palette.muted_foreground
                    }
                    .rgb()))
                    .child(icon(glyph, 14.))
                    .on_click(move |_, window, cx| {
                        actions(CardAction::ToggleDiff(index, value), window, cx)
                    }),
                    keyed_id("tip", &id),
                    label,
                    palette,
                )
            }),
        );

    let copy_btn = copy_button(
        SharedString::from(format!("{}-rw-copy-{index}", state.id)),
        card.clean_text.clone(),
        palette,
        window,
        cx,
    );
    let speak_slot = format!("{}-rw-{index}", state.id);
    let speak_btn = speak_button(
        SharedString::from(format!("{}-rw-speak-{index}", state.id)),
        speak_slot.clone(),
        card.clean_text.clone(),
        state.learn_target.to_owned(),
        palette,
        (state.speech_status)(&speak_slot),
        state.actions.clone(),
    );

    let adjust_quote = QuoteInput {
        text: card.clean_text.clone(),
        intent: "adjust".into(),
        style: None,
        style_instruction: None,
        target: Some(state.learn_target.to_owned()),
    };
    let ask_quote = QuoteInput {
        text: card.clean_text.clone(),
        intent: "ask".into(),
        style: None,
        style_instruction: None,
        target: Some(state.learn_target.to_owned()),
    };
    let actions_adjust = state.actions.clone();
    let actions_ask = state.actions.clone();

    let tab = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .text_color(rgb(palette.secondary_foreground.rgb()))
        .child(card.tab.clone())
        .when_some(card.sub.as_ref(), |row, sub| {
            row.child(
                div()
                    .mx(px(2.))
                    .w(px(1.))
                    .h(px(14.))
                    .bg(rgba_alpha(palette.secondary_foreground, 0.25)),
            )
            .child(sub.clone())
        });

    let body = div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(12.))
                .px(px(18.))
                .pt(px(14.))
                .pb(px(4.))
                .child(text)
                .child(diff_seg),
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
                .child(div().flex_1())
                .child(
                    mumo_button(
                        SharedString::from(format!("{}-rw-adjust-{index}", state.id)),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        palette,
                    )
                    .child(icon(I::PencilSimpleLine, 16.))
                    .child(ui_text!("messages.correction.adjust"))
                    .on_click(move |_, window, cx| {
                        actions_adjust(CardAction::QuoteAdjust(adjust_quote.clone()), window, cx)
                    }),
                )
                .child(
                    mumo_button(
                        SharedString::from(format!("{}-rw-ask-{index}", state.id)),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        palette,
                    )
                    .child(icon(I::ChatCircleDots, 16.))
                    .child(ui_text!("messages.correction.ask"))
                    .on_click(move |_, window, cx| {
                        actions_ask(CardAction::QuoteAsk(ask_quote.clone()), window, cx)
                    }),
                ),
        );

    let body = body.when(!card.notes.is_empty(), |body| {
        body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(18.))
                .pb(px(14.))
                .text_size(px(15.2))
                .line_height(px(25.84))
                .children(card.notes.iter().enumerate().map(|(note_index, note)| {
                    div()
                        .flex()
                        .items_start()
                        .gap(px(10.))
                        .child(
                            div()
                                .mt(px(12.))
                                .size(px(6.))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(rgb(palette.primary.rgb())),
                        )
                        .child(div().flex_1().min_w_0().child(emphasized_text(
                            format!("{}-note-{index}-{note_index}", state.id),
                            note["term"].as_str().unwrap_or_default(),
                            "",
                            note["text"].as_str().unwrap_or_default(),
                        )))
                })),
        )
    });
    result_card(palette, body).tab(tab).into_any_element()
}

fn diff_text(segments: &[Segment], visibility: f32, palette: &ThemePalette) -> AnyElement {
    // Very long and bidirectional paragraphs use the full text shaper.
    if segments
        .iter()
        .map(|segment| segment.text.len())
        .sum::<usize>()
        > 6000
        || segments.iter().any(|segment| {
            segment
                .text
                .chars()
                .any(|ch| matches!(ch, '\u{0590}'..='\u{08ff}'))
                || segment
                    .text
                    .split_whitespace()
                    .any(|word| word.chars().count() > 60)
        })
    {
        return shaped_diff(segments, visibility, palette);
    }
    let mut tokens = Vec::new();
    for segment in segments {
        if segment.kind == SegmentKind::Del {
            if visibility > 0. {
                tokens.extend(segment.text.split_whitespace().map(|text| DiffToken {
                    kind: segment.kind,
                    text: text.to_owned().into(),
                    first: true,
                    last: true,
                }));
            }
            continue;
        }
        let mut words = segment.text.split_word_bounds().peekable();
        let mut first = true;
        while let Some(text) = words.next() {
            let last = words.peek().is_none_or(|next| next.contains('\n'));
            tokens.push(DiffToken {
                kind: segment.kind,
                text: text.to_owned().into(),
                first,
                last,
            });
            first = text.contains('\n');
        }
    }
    DiffFlow {
        tokens,
        visibility,
        palette: *palette,
    }
    .into_any_element()
}

struct DiffToken {
    kind: SegmentKind,
    text: SharedString,
    first: bool,
    last: bool,
}

#[derive(IntoElement)]
struct DiffFlow {
    tokens: Vec<DiffToken>,
    visibility: f32,
    palette: ThemePalette,
}

const DIFF_ROW_HEIGHT: f32 = 30.;
const DIFF_HIGHLIGHT_HEIGHT: f32 = 24.;
const DIFF_ROW_INSET: f32 = (DIFF_ROW_HEIGHT - DIFF_HIGHLIGHT_HEIGHT) / 2.;

impl RenderOnce for DiffFlow {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let font = window.text_style().font();
        let opacity = self.visibility;
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_start()
            .w_full()
            .line_height(px(DIFF_ROW_HEIGHT));
        let mut last_break = true;
        for DiffToken {
            kind,
            text: token,
            first,
            last,
        } in self.tokens
        {
            if token.contains('\n') {
                row =
                    row.child(
                        div()
                            .w_full()
                            .h(px(if last_break { DIFF_ROW_HEIGHT } else { 0. })),
                    );
                last_break = true;
                continue;
            }
            last_break = false;
            let text = div().whitespace_nowrap().child(token.clone());
            let element = match kind {
                SegmentKind::Equal => text,
                SegmentKind::Del => {
                    let bad = self.palette.status.bad;
                    let color: Hsla = rgb(bad.color.rgb()).into();
                    let run = TextRun {
                        len: token.len(),
                        font: font.clone(),
                        color,
                        strikethrough: None,
                        background_color: None,
                        underline: None,
                    };
                    let width = window
                        .text_system()
                        .shape_line(token.clone(), px(17.), &[run], None)
                        .width;
                    div()
                        .w((width + px(10.)) * opacity)
                        .mr(px(4.0 * opacity))
                        .h(px(DIFF_ROW_HEIGHT))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .opacity(opacity)
                        .relative()
                        .top(px(-2. * (1. - opacity)))
                        .child(
                            div()
                                .absolute()
                                .top(px(DIFF_ROW_INSET))
                                .left_0()
                                .w(width + px(10.))
                                .h(px(DIFF_HIGHLIGHT_HEIGHT))
                                .rounded(px(5.))
                                .bg(rgba_alpha(bad.color, bad.background_alpha))
                                .child(
                                    div()
                                        .relative()
                                        .top(px(-DIFF_ROW_INSET))
                                        .whitespace_nowrap()
                                        .px(px(5.))
                                        .child(StyledText::new(token.clone()).with_highlights([(
                                            0..token.len(),
                                            HighlightStyle {
                                                color: Some(color),
                                                strikethrough: Some(StrikethroughStyle {
                                                    thickness: px(1.5),
                                                    color: Some(color),
                                                }),
                                                ..HighlightStyle::default()
                                            },
                                        )])),
                                ),
                        )
                }
                SegmentKind::Ins if opacity > 0. => {
                    let good = self.palette.status.good;
                    div()
                        .relative()
                        .whitespace_nowrap()
                        .when(first, |text| text.pl(px(5. * opacity)))
                        .when(last, |text| text.pr(px(5. * opacity)))
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(px(DIFF_ROW_INSET))
                                .h(px(DIFF_HIGHLIGHT_HEIGHT))
                                .when(first, |band| band.rounded_l(px(5.)))
                                .when(last, |band| band.rounded_r(px(5.)))
                                .bg(rgba_alpha(good.color, good.background_alpha * opacity)),
                        )
                        .text_color(rgb(mix_color_oklch(
                            self.palette.foreground,
                            good.color,
                            opacity,
                        )
                        .rgb()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text)
                }
                SegmentKind::Ins => text,
            };
            row = row.child(
                div()
                    .min_h(px(DIFF_ROW_HEIGHT))
                    .max_w(relative(1.))
                    .child(element),
            );
        }
        row
    }
}

fn shaped_diff(segments: &[Segment], visibility: f32, palette: &ThemePalette) -> AnyElement {
    let mut text = String::new();
    let mut styles = Vec::new();
    for segment in segments {
        if segment.kind == SegmentKind::Del && visibility < 0.5 {
            continue;
        }
        let start = text.len();
        text.push_str(&segment.text);
        if start == text.len() {
            continue;
        }
        let style = match segment.kind {
            SegmentKind::Del => {
                let color: Hsla = rgb(palette.status.bad.color.rgb()).into();
                HighlightStyle {
                    color: Some(color),
                    background_color: Some(Hsla {
                        a: palette.status.bad.background_alpha,
                        ..color
                    }),
                    strikethrough: Some(StrikethroughStyle {
                        thickness: px(1.5),
                        color: Some(color),
                    }),
                    ..HighlightStyle::default()
                }
            }
            SegmentKind::Ins if visibility > 0. => {
                let good = palette.status.good;
                HighlightStyle {
                    color: Some(
                        rgb(mix_color_oklch(palette.foreground, good.color, visibility).rgb())
                            .into(),
                    ),
                    background_color: Some(rgba_alpha(
                        good.color,
                        good.background_alpha * visibility,
                    )),
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..HighlightStyle::default()
                }
            }
            _ => HighlightStyle::default(),
        };
        styles.push((start..text.len(), style));
    }
    StyledText::new(text)
        .with_highlights(styles)
        .into_any_element()
}
