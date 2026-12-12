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
    document::{DocumentPage, PdfDocument},
    storage::session_pdfs::{PdfLocation, SessionPdfs},
    theme::ThemePalette,
};
use serde_json::Value;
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
    reply: &Value,
    source: &PdfPreviewSource,
    palette: &ThemePalette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let first_page = &reply["pages"][0];
    let Some(target) = reply["target"].as_str() else {
        return pdf_badge(palette).into_any_element();
    };
    if first_page.is_null() {
        return pdf_badge(palette).into_any_element();
    }
    let mut revision = DefaultHasher::new();
    target.hash(&mut revision);
    first_page.hash(&mut revision);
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
        let first_page = first_page.clone();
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
                            let layout: DocumentPage = serde_json::from_value(first_page).ok()?;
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
        .text_size(px(14.))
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
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(weight)
                .child(name.into()),
        )
        .child(
            div()
                .truncate()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(rgb(palette.muted_foreground.rgb()))
                .child(detail.into()),
        )
}

pub(super) fn document_card(
    id: &str,
    reply: &Value,
    palette: &ThemePalette,
    state: &MessageState,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let pages = reply["pages"].as_array().map_or(0, Vec::len);
    let actions = state.actions.clone();
    let msg_id = id.to_owned();
    let target = reply["target"].as_str().unwrap_or_default();
    let detail = if target.is_empty() {
        ui_fmt!("messages.document.document_card.pdf_page", pages = pages)
    } else {
        ui_fmt!(
            "messages.document.document_card.pdf_page_2",
            target = target,
            pages = pages
        )
    };
    let name = state
        .document_name
        .unwrap_or(ui_text!("messages.document.translated_document"))
        .to_owned();
    let hover = rgba_alpha(palette.primary, 0.10);
    let artwork = state.document_preview.as_ref().map_or_else(
        || pdf_badge(palette).into_any_element(),
        |source| thumbnail(id, reply, source, palette, window, cx),
    );
    let open = Button::new(SharedString::from(format!("open-doc-{id}")))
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
        .text_size(px(14.))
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
        });
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(open)
        .when_some(
            reply["untranslatedPassages"].as_u64().filter(|n| *n > 0),
            |body, count| {
                body.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(palette.muted_foreground.rgb()))
                        .child(ui_fmt!(
                            "messages.document.document_card.translation_source",
                            count = count
                        )),
                )
            },
        )
        .into_any_element()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PdfErrorAction {
    RepickPdf,
    Retry,
}

/// Classifies a PDF error reply into either a local open/read failure (where retrying the
/// unsaved file cannot succeed, so the user should pick another PDF) or a network/translation
/// failure (where retrying the saved PDF is appropriate).
pub(crate) fn classify_pdf_error_action(reply: &Value) -> PdfErrorAction {
    match reply["code"].as_str() {
        Some("pdf_open_failed") => PdfErrorAction::RepickPdf,
        _ => PdfErrorAction::Retry,
    }
}

pub(super) fn document_error_card(
    id: &str,
    reply: &Value,
    palette: &ThemePalette,
    state: &MessageState,
) -> AnyElement {
    let action_handler = state.actions.clone();
    let error_action = classify_pdf_error_action(reply);
    let message = reply["message"]
        .as_str()
        .or_else(|| reply["error"].as_str())
        .unwrap_or(ui_text!("messages.document.pdf_translation_failed"));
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
                        .text_size(px(12.))
                        .line_height(px(19.5))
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
                    .child(button_label)
                    .on_click(move |_, window, cx| {
                        action_handler(CardAction::RetryMessage, window, cx)
                    }),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pdf_open_failure_prompts_repick_instead_of_retry() {
        let open_err = json!({
            "type": "error",
            "code": "pdf_open_failed",
            "message": "PDF を開けませんでした。"
        });
        assert_eq!(
            classify_pdf_error_action(&open_err),
            PdfErrorAction::RepickPdf
        );

        let network_err = json!({
            "type": "error",
            "code": "request_failed",
            "message": "ネットワークエラー"
        });
        assert_eq!(
            classify_pdf_error_action(&network_err),
            PdfErrorAction::Retry
        );

        let legacy_err = json!({
            "type": "error",
            "message": "timeout"
        });
        assert_eq!(
            classify_pdf_error_action(&legacy_err),
            PdfErrorAction::Retry
        );
    }
}
