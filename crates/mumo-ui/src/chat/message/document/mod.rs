use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    RenderImage, SharedString, Styled, StyledImage, Window, base::Button, canvas, div, img,
    prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{
    document::PdfDocument,
    storage::{
        reply::{ErrorReply, StoredDocument, TranslationReply},
        session_pdfs::{PdfLocation, SessionPdfs},
    },
    theme::ThemePalette,
};
use tokio::{runtime::Handle, sync::Semaphore};
use tokio_util::sync::CancellationToken;

use super::{CardAction, MessageState};
use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon, icon_weighted},
    components::{ButtonSize, ButtonVariant, mumo_button},
    document::bitmap_image,
    motion::{EASE_OUT, entrance, rgba_alpha},
};

#[derive(Clone)]
pub(crate) struct PdfPreviewSource {
    pub location: PdfLocation,
    pub files: SessionPdfs,
    pub runtime: Handle,
}

#[derive(Default)]
struct Preview {
    cancellation: CancellationToken,
    requested: bool,
    ready: Option<(Arc<RenderImage>, Instant)>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

static THUMBNAIL_JOBS: Semaphore = Semaphore::const_new(2);

fn thumbnail(
    id: &str,
    reply: StoredDocument<'_>,
    source: &PdfPreviewSource,
    palette: &ThemePalette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(target) = reply.target() else {
        return pdf_badge(palette).into_any_element();
    };
    let Some(first_page) = reply.pages().next().filter(|page| !page.is_null()) else {
        return pdf_badge(palette).into_any_element();
    };
    let mut revision = DefaultHasher::new();
    target.hash(&mut revision);
    first_page.hash_layout(&mut revision);
    let key = SharedString::from(format!(
        "pdf-preview-{}-{id}-{}",
        source.location.session_id,
        revision.finish()
    ));
    let state = window.use_keyed_state(key, cx, |_, _| Preview::default());
    let current = state.read(cx);
    if let Some((image, since)) = current.ready.as_ref() {
        let progress = entrance(
            Some(*since),
            Instant::now(),
            Duration::ZERO,
            Duration::from_millis(180),
            EASE_OUT,
            window,
            cx,
        );
        return div()
            .flex_shrink_0()
            .w(px(64.))
            .h(px(88.))
            .child(
                img(image.clone())
                    .size_full()
                    .rounded(px(2.))
                    .object_fit(ObjectFit::Contain)
                    .opacity(progress),
            )
            .into_any_element();
    }

    let mut badge = pdf_badge(palette).relative();
    if !current.requested {
        let source = source.clone();
        let first_page = first_page.copy_layout();
        let target = target.to_owned();
        badge = badge.child(
            canvas(
                move |bounds, window, cx| {
                    if !window.content_mask().bounds.intersects(&bounds) {
                        return;
                    }
                    let cancellation = state.update(cx, |state, _| {
                        state.requested = true;
                        state.cancellation.clone()
                    });
                    let weak = state.downgrade();
                    let runtime = source.runtime.clone();
                    let task = runtime.spawn(async move {
                        let _permit = tokio::select! {
                            _ = cancellation.cancelled() => return None,
                            permit = THUMBNAIL_JOBS.acquire() => permit.ok()?,
                        };
                        tokio::task::spawn_blocking(move || {
                            let layout = first_page.decode().ok()?;
                            let bytes = source.files.load(&source.location).ok()?;
                            let bitmap = PdfDocument::render_page_preview(
                                bytes,
                                0,
                                280,
                                &layout,
                                &target,
                                &cancellation,
                            )
                            .ok()?;
                            bitmap_image(bitmap).ok().map(|(image, _)| image)
                        })
                        .await
                        .ok()
                        .flatten()
                    });
                    window
                        .spawn(cx, async move |cx| {
                            if let Ok(Some(image)) = task.await {
                                let _ = weak.update(cx, |state, cx| {
                                    state.ready = Some((image, Instant::now()));
                                    cx.notify();
                                });
                            }
                        })
                        .detach();
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        );
    }
    badge.into_any_element()
}

pub(super) fn document_surface(palette: &ThemePalette) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(16.))
        .w_full()
        .max_w(px(416.))
        .p(px(16.))
        .rounded(px(16.))
        .border_1()
        .border_color(rgba_alpha(palette.primary, 0.15))
        .bg(rgb(palette.card.rgb()))
        .text_role(TextRole::InteractiveItem)
}

pub(super) fn pdf_badge(palette: &ThemePalette) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(px(48.))
        .rounded(px(12.))
        .bg(rgba_alpha(palette.primary, 0.10))
        .text_color(rgb(palette.primary.rgb()))
        .child(icon_weighted(I::FilePdf, 24., PhosphorWeight::Light))
}

pub(super) fn pdf_card_labels(
    name: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    weight: FontWeight,
    palette: &ThemePalette,
) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .child(
            div()
                .truncate()
                .text_role(TextRole::Control)
                .font_weight(weight)
                .child(name.into()),
        )
        .child(
            div()
                .truncate()
                .text_role(TextRole::Helper)
                .text_color(rgb(palette.muted_foreground.rgb()))
                .child(detail.into()),
        )
}

pub(super) fn document_card(
    id: &str,
    reply: StoredDocument<'_>,
    palette: &ThemePalette,
    state: &MessageState,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let pages = reply.pages().len();
    let target = reply.target().unwrap_or_default();
    let detail = if target.is_empty() {
        ui_fmt!("messages.document.page_count", pages = pages)
    } else {
        ui_fmt!(
            "messages.document.target_page_count",
            target = target,
            pages = pages
        )
    };
    let artwork = state.document_preview.as_ref().map_or_else(
        || pdf_badge(palette).into_any_element(),
        |source| thumbnail(id, reply, source, palette, window, cx),
    );
    let open = document_button(id, detail, artwork, palette, state);
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(open)
        .when_some(
            reply.untranslated_passages().filter(|n| *n > 0),
            |body, count| {
                body.child(
                    div()
                        .text_role(TextRole::Label)
                        .text_color(rgb(palette.muted_foreground.rgb()))
                        .child(ui_fmt!(
                            "messages.document.untranslated_passages",
                            count = count
                        )),
                )
            },
        )
        .into_any_element()
}

pub(super) fn text_document_card(
    id: &str,
    reply: TranslationReply<'_>,
    palette: &ThemePalette,
    state: &MessageState,
) -> AnyElement {
    let name = state.document_name.unwrap_or_default();
    let format = std::path::Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("TXT")
        .to_ascii_uppercase();
    let body = reply.text().unwrap_or_default();
    let detail = ui_fmt!(
        "messages.document.text_detail",
        format = format,
        target = reply.target().unwrap_or_default(),
        lines = body.lines().count()
    );
    // A miniature of the translated lines, preserving indentation and blank lines.
    let preview = div()
        .w(px(64.))
        .h(px(88.))
        .flex_shrink_0()
        .overflow_hidden()
        .rounded(px(2.))
        .bg(rgb(palette.primary_foreground.rgb()))
        .border_1()
        .border_color(rgb(palette.border.rgb()))
        .p(px(6.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .children(body.lines().take(19).map(|line| {
            let indent = line
                .chars()
                .take_while(|c| c.is_whitespace())
                .take(12)
                .count() as f32;
            let width = line.trim().chars().take(40).count() as f32;
            let heading = line.trim_start().starts_with('#');
            div()
                .flex_shrink_0()
                .h(px(2.))
                .ml(px(indent))
                .w(px((width * 1.8).min(50. - indent)))
                .rounded_full()
                .bg(if heading {
                    rgba_alpha(palette.primary, 0.95)
                } else {
                    rgba_alpha(palette.primary, 0.48)
                })
        }));
    document_button(id, detail, preview.into_any_element(), palette, state).into_any_element()
}

fn document_button(
    id: &str,
    detail: String,
    artwork: AnyElement,
    palette: &ThemePalette,
    state: &MessageState,
) -> Button {
    let actions = state.actions.clone();
    let msg_id = id.to_owned();
    let name = state
        .document_name
        .unwrap_or(ui_text!("messages.document.translated_document"))
        .to_owned();
    let hover = rgba_alpha(palette.primary, 0.10);
    Button::new(SharedString::from(format!("open-doc-{id}")))
        .accessibility_label(name.clone())
        .flex()
        .items_center()
        .gap(px(16.))
        .w_full()
        .max_w(px(416.))
        .p(px(16.))
        .rounded(px(16.))
        .border_1()
        .border_color(rgba_alpha(palette.primary, 0.15))
        .bg(rgb(palette.card.rgb()))
        .hover(move |style| style.bg(hover))
        .cursor_pointer()
        .text_role(TextRole::Control)
        .child(artwork)
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(12.))
                .child(pdf_card_labels(name, detail, FontWeight::SEMIBOLD, palette))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(palette.primary.rgb()))
                        .child(icon(I::ArrowUpRight, 16.)),
                ),
        )
        .on_click(move |_, window, cx| {
            actions(
                CardAction::OpenDocument {
                    message_id: msg_id.clone(),
                },
                window,
                cx,
            )
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PdfErrorAction {
    RepickPdf,
    Retry,
}

/// Classifies a PDF error reply into either a local open/read failure (where retrying the
/// unsaved file cannot succeed, so the user should pick another PDF) or a network/translation
/// failure (where retrying the saved PDF is appropriate).
pub(crate) fn classify_pdf_error_action(reply: ErrorReply<'_>) -> PdfErrorAction {
    match reply.code() {
        Some("pdf_open_failed") => PdfErrorAction::RepickPdf,
        _ => PdfErrorAction::Retry,
    }
}

pub(super) fn document_error_card(
    id: &str,
    reply: ErrorReply<'_>,
    palette: &ThemePalette,
    state: &MessageState,
) -> AnyElement {
    let action_handler = state.actions.clone();
    let error_action = classify_pdf_error_action(reply);
    let message = super::error_detail(reply, ui_text!("messages.document.pdf_translation_failed"));
    let button_label = match error_action {
        PdfErrorAction::RepickPdf => ui_text!("messages.document.repick_pdf"),
        PdfErrorAction::Retry => ui_text!("common.retry"),
    };
    document_surface(palette)
        .child(pdf_badge(palette))
        .child(
            div()
                .flex()
                .flex_col()
                .items_start()
                .flex_1()
                .min_w_0()
                .gap(px(8.))
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(
                            state
                                .document_name
                                .unwrap_or(ui_text!("messages.document.translated_document"))
                                .to_owned(),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .text_role(TextRole::Label)
                        .text_color(rgb(palette.muted_foreground.rgb()))
                        .child(message.to_owned()),
                )
                .child(
                    mumo_button(
                        SharedString::from(format!("retry-{id}")),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        palette,
                    )
                    .text_label(button_label)
                    .on_click(move |_, window, cx| {
                        action_handler(CardAction::RetryMessage, window, cx)
                    }),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests;
