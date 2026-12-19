use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};

use crate::preferences;

use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Div, ElementId, Entity, FocusHandle, FontWeight,
    Image, ImageFormat, InteractiveElement, IntoElement, ObjectFit, ParentElement, Render,
    RenderOnce, SharedString, Styled, StyledImage, Window,
    base::{SelectableText, input::InputState},
    div, img,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    harness::types::QuoteInput,
    language::AUTO_SOURCE,
    quiz::Quiz,
    storage::{ChatMessage, Mode, Reply, ReplyBody, ReplyKind, reply::ErrorReply},
    theme::{ColorScheme, ThemePalette, mode_palette},
};
use serde_json::Value;

use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon, icon_weighted},
    components::{
        AssistantAvatar, AvatarMood, AvatarVariant, ButtonSize, ButtonVariant, assistant_avatar,
        gradient_text, keyed_id, mumo_button, mumo_progress, with_tooltip,
    },
    composer::mode_icon,
    motion::{EASE_OUT, EASE_SETTLE, PresenceState, PresenceTiming, entrance, rgba_alpha},
    speech_controller::{SpeechControls, SpeechPlaybackState, speech_language_code},
};

pub(crate) mod correction;
mod document;
pub(crate) use document::PdfPreviewSource;
mod markdown;
mod quiz;
mod translation;

use correction::correction_view;
use document::{document_card, document_error_card, document_surface, pdf_badge, pdf_card_labels};
pub(crate) use markdown::markdown_view;
use quiz::quiz_card;
pub(crate) use quiz::{quiz_answers, quiz_prompt_text, quiz_result};
use translation::{language_pair, translation_card};

const COPIED_FEEDBACK_MS: u64 = 1500;

/// Reserve a stable range for the selectable runs in each transcript message.
pub(crate) fn transcript_order(index: usize) -> u64 {
    (index as u64 + 1) << 32
}

/// Actions a card can ask the workspace to perform; the workspace owns the per-message state.
#[derive(Clone)]
pub enum CardAction {
    QuizPick(usize),
    QuizSubmit,
    QuizHint,
    QuizNext,
    QuizAsk,
    /// Show or hide the diff of rewrite card `usize`.
    ToggleDiff(usize, bool),
    ToggleBack,
    RetryBack,
    Speak {
        slot_id: String,
        text: String,
        language: String,
    },
    RetryMessage,
    OpenProviders,
    OpenDocument {
        message_id: String,
    },
    QuoteAdjust(QuoteInput),
    QuoteAsk(QuoteInput),
}

pub type CardActionHandler = Rc<dyn Fn(CardAction, &mut Window, &mut App)>;

/// The per-message UI state the workspace keeps while rendering a reply.
pub struct MessageState<'a> {
    pub document_name: Option<&'a str>,
    pub(crate) document_preview: Option<document::PdfPreviewSource>,
    pub id: &'a str,
    pub selection_order: u64,
    pub scheme: ColorScheme,
    /// Explicit per-rewrite-card diff toggles; `None` falls back to "diffs open when there are edits".
    pub diff_shown: &'a dyn Fn(usize) -> Option<bool>,
    pub speech: &'a SpeechControls,
    pub style_mark: &'a dyn Fn(&str) -> Option<&'a str>,
    pub learn_target: &'a str,
    pub back_open: bool,
    pub back_scroll: &'a gpui_kit::ScrollHandle,
    pub back_busy: bool,
    /// The message records a model the workspace can still resolve, so a failed back-translation can be retried.
    pub back_retriable: bool,
    pub arrived_at: Option<Instant>,
    pub actions: CardActionHandler,
    pub quiz: Option<QuizState<'a>>,
}

/// The workspace state a live quiz card needs to render and answer.
pub struct QuizState<'a> {
    pub grading_answer: Option<&'a str>,
    /// The assistant message id, used to keep element ids unique across quiz cards.
    pub key: String,
    pub quiz: Option<&'a Quiz>,
    pub picked: Option<usize>,
    pub input: Option<Entity<InputState>>,
    pub focus: FocusHandle,
    pub actions: CardActionHandler,
}

pub struct StreamView {
    scheme: ColorScheme,
    mode: Mode,
    learn_kind: Option<String>,
    text: String,
    document: Option<(String, bool)>,
    document_progress: Option<(usize, usize)>,
    selection_order: u64,
}

impl StreamView {
    pub fn new(
        scheme: ColorScheme,
        mode: Mode,
        learn_kind: Option<String>,
        document: Option<(String, bool)>,
        selection_order: u64,
    ) -> Self {
        Self {
            scheme,
            mode,
            learn_kind,
            text: String::new(),
            document,
            document_progress: None,
            selection_order,
        }
    }

    pub fn has_text(&self) -> bool {
        !self.text.is_empty()
    }

    pub fn update_output(
        &mut self,
        delta: &str,
        progress: Option<(usize, usize)>,
        cx: &mut Context<Self>,
    ) {
        self.text.push_str(delta);
        if progress.is_some() {
            self.document_progress = progress;
        }
        cx.notify();
    }
}

impl Render for StreamView {
    fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let palette = mode_palette(self.mode, self.scheme);
        let working_label = match self.mode {
            Mode::Translate => ui_text!("common.translating"),
            Mode::Learn if self.learn_kind.as_deref() == Some(preferences::CORRECTION) => {
                ui_text!("messages.correcting")
            }
            _ => ui_text!("messages.thinking"),
        };
        let mut root = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .min_w_0()
            .child(assistant_status_line(
                "stream-status",
                AvatarMood::Thinking,
                working_label,
                true,
                &palette,
            ));
        if let Some((name, is_text)) = &self.document {
            root = root.child(
                document_surface(&palette)
                    .child(if *is_text {
                        div().child(icon(I::FileText, 24.))
                    } else {
                        pdf_badge(&palette)
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(7.))
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .gap(px(8.))
                                    .text_role(TextRole::Label)
                                    .text_color(rgb(palette.muted_foreground.rgb()))
                                    .child(ui_text!("messages.processing"))
                                    .children(self.document_progress.map(|(completed, total)| {
                                        if *is_text {
                                            div().child(format!("{completed} / {total}"))
                                        } else {
                                            div().child(ui_fmt!(
                                                "messages.document.translation_progress",
                                                completed = completed,
                                                total = total
                                            ))
                                        }
                                    })),
                            )
                            .child(
                                mumo_progress("document-translation-progress", None, &palette)
                                    .height(4.0),
                            ),
                    ),
            );
        } else if !self.text.is_empty() {
            root = root.child(markdown::markdown_at(
                &self.text,
                None,
                &palette,
                self.scheme,
                self.selection_order,
            ));
        }
        root
    }
}

pub fn mode_divider(mode: Mode, switched: bool, scheme: ColorScheme) -> AnyElement {
    let palette = mode_palette(mode, scheme);
    let label = match mode {
        Mode::Translate => ui_text!("common.translate"),
        Mode::Talk => ui_text!("messages.mode_divider.chat"),
        Mode::Learn => ui_text!("common.learn"),
    };
    let text = if switched {
        ui_fmt!("messages.mode_divider.switched", label = label)
    } else {
        label.to_owned()
    };
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .w_full()
        .text_role(TextRole::Label)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(palette.primary.rgb()))
        .child(div().flex_1().h(px(1.)).bg(rgb(palette.border.rgb())))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .w(px(24.))
                .h(px(24.))
                .rounded_full()
                .bg(rgb(palette.accent.rgb()))
                .text_color(rgb(palette.accent_foreground.rgb()))
                .child(icon(mode_icon(mode), 14.)),
        )
        .child(SharedString::from(text))
        .child(div().flex_1().h(px(1.)).bg(rgb(palette.border.rgb())))
        .into_any_element()
}

pub fn user_message(
    message: &ChatMessage,
    next_reply: Option<&Reply>,
    selection_order: u64,
    palette: &ThemePalette,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let ChatMessage::User {
        id,
        text,
        mode,
        extra,
        attachment,
    } = message
    else {
        return div();
    };
    let id: SharedString = id.clone().into();
    let learn_kind = extra.get("learnKind").and_then(Value::as_str);
    let large_text = attachment
        .as_ref()
        .is_some_and(|f| f["mimeType"] == "text/plain" && f["large"] == true);
    let pdf = attachment
        .as_ref()
        .filter(|file| large_text || file["mimeType"] == "application/pdf");
    let quote = extra.get("quote");
    let quote_text = quote.and_then(|quote| quote["text"].as_str());
    let translation = next_reply.and_then(Reply::translation);
    let target = translation.and_then(|reply| reply.target());
    let source = translation
        .and_then(|reply| reply.preferred_source())
        .filter(|name| *name != AUTO_SOURCE)
        .unwrap_or(ui_text!("messages.user_message.language_undetected"));
    let show_body = !large_text
        && (pdf.is_none()
            || !text.is_empty()
            || quote_text.is_some()
            || target.is_some()
            || *mode == Mode::Learn);
    let image = attachment
        .as_ref()
        .filter(|_| pdf.is_none())
        .and_then(|attachment| {
            let state =
                window.use_keyed_state(keyed_id("user-image", &id.clone().into()), cx, |_, _| {
                    let format = match attachment["mimeType"].as_str()? {
                        "image/png" => ImageFormat::Png,
                        "image/jpeg" => ImageFormat::Jpeg,
                        "image/webp" => ImageFormat::Webp,
                        "image/gif" => ImageFormat::Gif,
                        _ => return None,
                    };
                    let bytes = STANDARD.decode(attachment["data"].as_str()?).ok()?;
                    Some(Arc::new(Image::from_bytes(format, bytes)))
                });
            state.read(cx).clone()
        });
    div().w_full().flex().justify_end().child(
        div()
            .flex()
            .flex_col()
            .items_end()
            .max_w(gpui_kit::relative(0.78))
            .min_w_0()
            .when_some(pdf, |col, file| {
                let detail = if large_text {
                    ui_fmt!("workspace.attachment.lines", count = text.lines().count())
                } else {
                    match file["size"].as_u64() {
                        Some(bytes) if bytes >= 1_000_000 => {
                            format!("PDF · {:.1} MB", bytes as f64 / 1_000_000.)
                        }
                        Some(bytes) => format!("PDF · {:.1} KB", bytes as f64 / 1000.),
                        None => "PDF".into(),
                    }
                };
                col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .w(px(256.))
                        .max_w_full()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(rgb(palette.input.rgb()))
                        .bg(rgb(palette.card.rgb()))
                        .px(px(12.))
                        .py(px(10.))
                        .text_color(rgb(palette.card_foreground.rgb()))
                        .child(
                            div()
                                .flex()
                                .size(px(36.))
                                .flex_shrink_0()
                                .items_center()
                                .justify_center()
                                .rounded(px(8.))
                                .bg(rgba_alpha(palette.primary, 0.12))
                                .text_color(rgb(palette.primary.rgb()))
                                .child(icon(
                                    if large_text { I::FileText } else { I::FilePdf },
                                    20.,
                                )),
                        )
                        .child(pdf_card_labels(
                            file["name"].as_str().unwrap_or("PDF").to_owned(),
                            detail,
                            FontWeight::MEDIUM,
                            palette,
                        )),
                )
            })
            .when_some(quote_text, |col, quote_text| {
                col.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(6.))
                        .max_w_full()
                        .rounded(px(18.))
                        .when(pdf.is_some(), |row| row.mt(px(8.)))
                        .bg(rgba_alpha(palette.foreground, 0.10))
                        .text_color(rgba_alpha(palette.foreground, 0.60))
                        .text_role(TextRole::Label)
                        .px(px(12.))
                        .pt(px(6.))
                        .pb(px(18.))
                        .child(
                            div()
                                .flex_shrink_0()
                                .mt(px(2.))
                                .child(icon(I::ArrowBendUpLeft, 12.)),
                        )
                        .child(div().min_w_0().line_clamp(2).child(quote_text.to_owned())),
                )
            })
            .when(show_body, |col| {
                col.child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .max_w_full()
                        .when(quote_text.is_some(), |bubble| bubble.mt(px(-10.)))
                        .when(quote_text.is_none() && pdf.is_some(), |bubble| {
                            bubble.mt(px(8.))
                        })
                        .px(px(16.))
                        .py(px(10.))
                        .rounded(px(22.))
                        .rounded_br(px(6.))
                        .bg(rgb(palette.accent.rgb()))
                        .text_color(rgb(palette.accent_foreground.rgb()))
                        .when_some(target, |bubble, target| {
                            bubble.child(
                                language_pair(source, target)
                                    .text_role(TextRole::Label)
                                    .mb(px(4.))
                                    .text_color(rgba_alpha(palette.accent_foreground, 0.80)),
                            )
                        })
                        .when(*mode == Mode::Learn, |view| {
                            view.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .mb(px(4.))
                                    .text_role(TextRole::Label)
                                    .text_color(rgba_alpha(palette.accent_foreground, 0.80))
                                    .child(icon(mode_icon(Mode::Learn), 13.))
                                    .child(match learn_kind {
                                        Some(kind) => {
                                            ui_fmt!(
                                                "messages.user_message.learn_kind",
                                                kind = preferences::label(kind)
                                            )
                                        }
                                        None => ui_text!("common.learn").to_owned(),
                                    }),
                            )
                        })
                        .when_some(image, |bubble, image| {
                            bubble.child(
                                img(image)
                                    .max_h(px(256.))
                                    .max_w_full()
                                    .rounded(px(8.))
                                    .object_fit(ObjectFit::Contain),
                            )
                        })
                        .when(!text.is_empty(), |bubble| {
                            bubble.child(
                                div().text_role(TextRole::Body).child(
                                    SelectableText::new(id, text.clone())
                                        .document_order(selection_order),
                                ),
                            )
                        })
                        .when_some(
                            attachment
                                .as_ref()
                                .and(translation)
                                .and_then(|reply| reply.source_text()),
                            |bubble, source| {
                                bubble.child(div().mt(px(8.)).child(source.to_owned()))
                            },
                        )
                        .children(
                            [
                                ("style", ui_text!("common.writing_style")),
                                ("language", ui_text!("messages.user_message.language_label")),
                            ]
                            .into_iter()
                            .filter_map(|(key, label)| {
                                quote.and_then(|quote| quote[key].as_str()).map(|choice| {
                                    div().mt(px(4.)).font_weight(FontWeight::SEMIBOLD).child(
                                        ui_fmt!(
                                            "messages.user_message.set_choice",
                                            label = label,
                                            choice = if key == "language" {
                                                crate::i18n::language_label_by_name(choice)
                                            } else {
                                                preferences::style_label(choice)
                                            }
                                        ),
                                    )
                                })
                            }),
                        ),
                )
            }),
    )
}

pub fn reply_message(
    id: String,
    reply: &Reply,
    palette: &ThemePalette,
    state: &MessageState,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let kind = reply.kind();
    let translation = reply.translation();
    let back_error = translation.and_then(|reply| reply.back_error());
    let back_ready = translation
        .and_then(|reply| reply.back())
        .is_some_and(|text| !text.trim().is_empty());

    let (status_label, mood, thinking) = match kind {
        ReplyKind::Document => (ui_text!("common.translated"), AvatarMood::Happy, false),
        ReplyKind::Error if state.document_name.is_some() => (
            ui_text!("messages.translation_failed"),
            AvatarMood::Sad,
            false,
        ),
        ReplyKind::Translation if state.back_open && state.back_busy => (
            ui_text!("messages.back_translating"),
            AvatarMood::Thinking,
            true,
        ),
        ReplyKind::Translation if state.back_open && back_error.is_some() && !back_ready => (
            ui_text!("messages.back_translation_failed"),
            AvatarMood::Sad,
            false,
        ),
        ReplyKind::Translation if state.back_open => (
            ui_text!("messages.back_translated"),
            AvatarMood::Happy,
            false,
        ),
        ReplyKind::Translation => (ui_text!("common.translated"), AvatarMood::Happy, false),
        ReplyKind::Answer => (ui_text!("messages.answered"), AvatarMood::Happy, false),
        ReplyKind::Correction => (ui_text!("messages.corrected"), AvatarMood::Happy, false),
        ReplyKind::Quiz => (ui_text!("messages.quiz_ready"), AvatarMood::Happy, false),
        ReplyKind::Error => (ui_text!("messages.error_occurred"), AvatarMood::Sad, false),
        ReplyKind::Other => (ui_text!("messages.answered"), AvatarMood::Neutral, false),
    };

    let body: AnyElement = match reply.body() {
        ReplyBody::Answer(reply) => {
            return conversation_answer(
                reply.markdown().unwrap_or_default(),
                state.into(),
                palette,
                state.scheme,
                state.arrived_at,
                window,
                cx,
            );
        }
        ReplyBody::Translation(reply) if state.document_name.is_some() => {
            document::text_document_card(&id, reply, palette, state)
        }
        ReplyBody::Translation(reply) => translation_card(&id, reply, palette, state, window, cx),
        ReplyBody::Correction(reply) => correction_view(reply, palette, state, window, cx),
        ReplyBody::Quiz(reply) => match &state.quiz {
            Some(quiz) => quiz_card(reply, palette, quiz, state, cx),
            None => div()
                .flex()
                .flex_col()
                .gap(px(7.))
                .child(
                    div()
                        .text_role(TextRole::Label)
                        .text_color(rgb(palette.primary.rgb()))
                        .child(
                            reply
                                .topic()
                                .unwrap_or(ui_text!("messages.quiz.exercise"))
                                .to_owned(),
                        ),
                )
                .child(markdown_view(
                    reply.prompt().unwrap_or_default(),
                    Some(state.into()),
                    palette,
                    state.scheme,
                ))
                .into_any_element(),
        },
        ReplyBody::Document(reply) => document_card(&id, reply, palette, state, window, cx),
        ReplyBody::Error(reply) if state.document_name.is_some() => {
            document_error_card(&id, reply, palette, state)
        }
        ReplyBody::Error(reply) => error_reply_card(&id, reply, palette, state),
        ReplyBody::Other => div()
            .child(reply.history_text().unwrap_or_default().to_owned())
            .into_any_element(),
    };

    reply_frame(
        &id,
        (mood, status_label, thinking),
        body,
        state.arrived_at,
        palette,
        window,
        cx,
    )
}

pub(crate) fn conversation_answer(
    text: &str,
    controls: MessageControls<'_>,
    palette: &ThemePalette,
    scheme: ColorScheme,
    arrived_at: Option<Instant>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let id = controls.id;
    let body = markdown_view(text, Some(controls), palette, scheme).into_any_element();
    reply_frame(
        id,
        (AvatarMood::Happy, ui_text!("messages.answered"), false),
        body,
        arrived_at,
        palette,
        window,
        cx,
    )
}

fn reply_frame(
    id: &str,
    (mood, status_label, thinking): (AvatarMood, &'static str, bool),
    body: AnyElement,
    arrived_at: Option<Instant>,
    palette: &ThemePalette,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let progress = entrance(
        arrived_at,
        Instant::now(),
        Duration::ZERO,
        Duration::from_millis(400),
        EASE_SETTLE,
        window,
        cx,
    );
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .w_full()
        .min_w_0()
        .child(assistant_status_line(
            SharedString::from(format!("status-{id}")),
            mood,
            status_label,
            thinking,
            palette,
        ))
        .child(
            div()
                .relative()
                .top(px(12.0 * (1.0 - progress)))
                .opacity(progress)
                .child(body),
        )
}

fn assistant_status_line(
    id: impl Into<gpui_kit::ElementId>,
    mood: AvatarMood,
    label: &'static str,
    shimmer: bool,
    palette: &ThemePalette,
) -> Div {
    let id = id.into();
    let av_id = keyed_id("av", &id);
    let txt_id = keyed_id("txt", &id);
    let av: AssistantAvatar = assistant_avatar(av_id, AvatarVariant::Ghost, mood, 32.0);
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .text_role(TextRole::Secondary)
        .text_color(rgb(palette.muted_foreground.rgb()))
        .child(av)
        .child(if shimmer {
            gradient_text(txt_id, label, palette)
                .size(13.0)
                .into_any_element()
        } else {
            div().child(label).into_any_element()
        })
}

#[derive(IntoElement)]
struct GlyphSwap {
    id: ElementId,
    active: bool,
    off: (I, PhosphorWeight),
    on: (I, PhosphorWeight),
}

impl RenderOnce for GlyphSwap {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let timing = PresenceTiming::new(150, EASE_OUT);
        let reduce_motion = cx.reduce_motion();
        let motion = window.use_keyed_state(self.id, cx, |_, _| PresenceState::new(self.active));
        let (progress, moving) = motion.update(cx, |state, _| {
            state.sample_open(self.active, Instant::now(), (timing, timing), reduce_motion)
        });
        if moving {
            window.request_animation_frame();
        }
        div().relative().size(px(16.)).children(
            [(self.off, 1. - progress), (self.on, progress)]
                .into_iter()
                .filter(|(_, opacity)| *opacity > 0.)
                .map(|((glyph, weight), opacity)| {
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(opacity)
                        .child(icon_weighted(glyph, 8. + opacity * 8., weight))
                }),
        )
    }
}

#[derive(Default)]
struct CopyButtonState {
    generation: u64,
    copied: bool,
}

fn copy_button(
    id: impl Into<gpui_kit::ElementId>,
    text: String,
    palette: &ThemePalette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = id.into();
    let state = window.use_keyed_state(keyed_id("copy-state", &id), cx, |_, _| {
        CopyButtonState::default()
    });
    let copied = state.read(cx).copied;
    let tip_id = keyed_id("copy-tip", &id);
    let label = if copied {
        ui_text!("common.copied")
    } else {
        ui_text!("common.copy")
    };

    let state_for_click = state.clone();
    let swap_id = keyed_id("copy-glyphs", &id);
    let btn = mumo_button(id, ButtonVariant::Ghost, ButtonSize::IconSm, palette)
        .accessibility_label(ui_text!("common.copy"))
        .child(GlyphSwap {
            id: swap_id,
            active: copied,
            off: (I::Copy, PhosphorWeight::Regular),
            on: (I::Check, PhosphorWeight::Regular),
        })
        .when(copied, |b| b.text_color(rgb(palette.primary.rgb())))
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            let generation = state_for_click.update(cx, |st, cx| {
                st.generation = st.generation.wrapping_add(1);
                st.copied = true;
                cx.notify();
                st.generation
            });
            let weak = state_for_click.downgrade();
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(COPIED_FEEDBACK_MS))
                    .await;
                cx.update(|cx| {
                    if let Some(entity) = weak.upgrade() {
                        entity.update(cx, |st, cx| {
                            if st.generation == generation {
                                st.copied = false;
                                cx.notify();
                            }
                        });
                    }
                });
            })
            .detach();
        });

    with_tooltip(btn, tip_id, label, palette).into_any_element()
}

#[derive(Clone, Copy)]
pub(crate) struct MessageControls<'a> {
    pub id: &'a str,
    pub selection_order: u64,
    pub speech: &'a SpeechControls,
    pub actions: &'a CardActionHandler,
}

impl<'a> From<&'a MessageState<'_>> for MessageControls<'a> {
    fn from(state: &'a MessageState<'_>) -> Self {
        Self {
            id: state.id,
            selection_order: state.selection_order,
            speech: state.speech,
            actions: &state.actions,
        }
    }
}

fn speak_button<'a>(
    id: impl Into<gpui_kit::ElementId>,
    slot_id: String,
    text: String,
    language: String,
    palette: &ThemePalette,
    state: impl Into<MessageControls<'a>>,
) -> AnyElement {
    let state = state.into();
    let actions = state.actions.clone();
    let status = state.speech.status(&slot_id);
    let id = id.into();
    let tip_id = keyed_id("speak-tip", &id);
    let speaking = status.is_some_and(SpeechPlaybackState::is_busy);
    let is_error = matches!(status, Some(SpeechPlaybackState::Error(_)));
    let available =
        speech_language_code(&language).is_some_and(|code| state.speech.languages.contains(code));
    let disabled = !speaking && (text.trim().is_empty() || !available);

    let tip = match status {
        _ if disabled && !available => {
            ui_text!("settings.speech.language_voices.voice_none_for_lang").into()
        }
        Some(SpeechPlaybackState::Error(msg)) => msg.clone(),
        Some(SpeechPlaybackState::Loading | SpeechPlaybackState::Playing) => {
            ui_text!("common.stop_speech").into()
        }
        None => ui_text!("common.read_aloud").into(),
    };
    let mut btn = mumo_button(
        id.clone(),
        ButtonVariant::Ghost,
        ButtonSize::IconSm,
        palette,
    )
    .accessibility_label(tip.clone())
    .disabled(disabled)
    .child(if is_error {
        icon(I::WarningCircle, 16.).into_any_element()
    } else {
        GlyphSwap {
            id: keyed_id("speak-glyphs", &id),
            active: speaking,
            off: (I::SpeakerHigh, PhosphorWeight::Regular),
            on: (I::Stop, PhosphorWeight::Fill),
        }
        .into_any_element()
    });
    if disabled {
        btn = btn.opacity(0.5);
    } else if is_error {
        btn = btn.text_color(rgb(palette.destructive.rgb()));
    } else if speaking {
        btn = btn.text_color(rgb(palette.primary.rgb()));
    }
    btn = btn.on_click(move |_, window, cx| {
        actions(
            CardAction::Speak {
                slot_id: slot_id.clone(),
                text: text.clone(),
                language: language.clone(),
            },
            window,
            cx,
        );
    });

    with_tooltip(
        div().id(keyed_id("speak-wrap", &id)).child(btn),
        tip_id,
        tip,
        palette,
    )
    .into_any_element()
}

fn error_detail<'a>(reply: ErrorReply<'a>, fallback: &'a str) -> &'a str {
    if reply.code() == Some("chatgpt_usage_limit") {
        return ui_text!("workspace.turn.usage_limit_hint");
    }
    [reply.message(), reply.legacy_error()]
        .into_iter()
        .flatten()
        .find(|text| !text.trim().is_empty())
        .unwrap_or(fallback)
}

pub(crate) fn error_card(palette: &ThemePalette, body: impl IntoElement) -> AnyElement {
    crate::components::result_card(
        palette,
        div()
            .w_full()
            .min_w_0()
            .rounded(px(18.))
            .border_1()
            .border_color(rgba_alpha(palette.destructive, 0.40))
            .bg(rgba_alpha(palette.destructive, 0.10))
            .p(px(16.))
            .text_color(rgb(palette.destructive.rgb()))
            .child(body),
    )
    .into_any_element()
}

fn error_reply_card(
    id: &str,
    reply: ErrorReply<'_>,
    palette: &ThemePalette,
    state: &MessageState,
) -> AnyElement {
    let code = reply.code().unwrap_or_default();
    let retry_action = state.actions.clone();
    let providers_action = state.actions.clone();

    let body = div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(12.))
        .w_full()
        .child(
            div()
                .w_full()
                .child(error_detail(reply, ui_text!("messages.response_error.error")).to_owned()),
        )
        .when(code != "scope_blocked", |card| {
            card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        mumo_button(
                            SharedString::from(format!("retry-msg-{id}")),
                            ButtonVariant::Outline,
                            ButtonSize::Sm,
                            palette,
                        )
                        .child(icon(I::ArrowClockwise, 15.))
                        .text_label(ui_text!("common.retry"))
                        .on_click(move |_, window, cx| {
                            retry_action(CardAction::RetryMessage, window, cx)
                        }),
                    )
                    .when(code == "not_configured", |row| {
                        row.child(
                            mumo_button(
                                SharedString::from(format!("open-providers-{id}")),
                                ButtonVariant::Default,
                                ButtonSize::Sm,
                                palette,
                            )
                            .child(icon(I::Plug, 15.))
                            .text_label(ui_text!("messages.response_error.provider_settings"))
                            .on_click(move |_, window, cx| {
                                providers_action(CardAction::OpenProviders, window, cx)
                            }),
                        )
                    }),
            )
        });
    error_card(palette, body)
}

#[cfg(test)]
mod tests;
