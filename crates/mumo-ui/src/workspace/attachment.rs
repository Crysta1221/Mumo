use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui_kit::{
    ClipboardEntry, Context, Div, ExternalPaths, FontWeight, ImageFormat, InteractiveElement,
    ParentElement, Styled, Window, div, px, rgb,
};
use mumo_core::{
    document::PdfDocument,
    harness::{
        stream::TurnEvent,
        types::{RunTurnInput, RunTurnOutput},
    },
    paths::AppPaths,
    storage::{
        Mode, SessionStore,
        session_pdfs::{PdfLocation, SessionPdfs},
    },
    theme::ThemePalette,
};
use serde_json::{Value, json};
use std::path::Path;

use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon_weighted},
    composer::ComposerSetupState,
    motion::rgba_alpha,
    settings::SettingsSection,
};

use super::Workspace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttachmentDispatch {
    TranslateImmediately,
    StageInComposer,
    Blocked(AttachmentBlockReason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttachmentBlockReason {
    NoProvider,
    ModelUnselected,
    ReauthRequired,
    LearnModeUnsupported,
    UnsupportedImage,
    UnsupportedPdf,
}

/// Use the same rules for file selection, clipboard and drop.
pub(crate) fn decide_attachment_dispatch(
    mode: Mode,
    is_pdf: bool,
    setup_state: &ComposerSetupState,
    (can_image, can_pdf): (bool, bool),
) -> AttachmentDispatch {
    if mode == Mode::Learn {
        return AttachmentDispatch::Blocked(AttachmentBlockReason::LearnModeUnsupported);
    }
    match setup_state {
        ComposerSetupState::NoProvider => {
            return AttachmentDispatch::Blocked(AttachmentBlockReason::NoProvider);
        }
        ComposerSetupState::ModelUnselected | ComposerSetupState::ModeNeedsCompatibleModel => {
            return AttachmentDispatch::Blocked(AttachmentBlockReason::ModelUnselected);
        }
        ComposerSetupState::ReauthRequired { .. } => {
            return AttachmentDispatch::Blocked(AttachmentBlockReason::ReauthRequired);
        }
        ComposerSetupState::Ready => {}
    }
    if is_pdf {
        if mode != Mode::Translate || !can_pdf {
            return AttachmentDispatch::Blocked(AttachmentBlockReason::UnsupportedPdf);
        }
        return AttachmentDispatch::TranslateImmediately;
    }
    if !can_image {
        return AttachmentDispatch::Blocked(AttachmentBlockReason::UnsupportedImage);
    }
    match mode {
        Mode::Translate => AttachmentDispatch::TranslateImmediately,
        Mode::Talk => AttachmentDispatch::StageInComposer,
        Mode::Learn => AttachmentDispatch::Blocked(AttachmentBlockReason::LearnModeUnsupported),
    }
}

#[derive(Clone, Copy)]
pub(super) enum Picker {
    Available,
    Pdf,
    Image,
}

impl Workspace {
    pub(super) fn clear_attachment(&mut self) {
        self.attachment_request = self.attachment_request.wrapping_add(1);
        self.reading_attachment = false;
        self.attachment = None;
    }

    fn begin_attachment(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(u64, u64)> {
        if self.reading_attachment
            || self.loading.is_some()
            || self.dialog.is_some()
            || self.open_document.is_some()
            || self
                .settings_view
                .as_ref()
                .is_some_and(|s| s.read(cx).is_open())
        {
            return None;
        }
        if self
            .session
            .as_ref()
            .is_some_and(|file| self.jobs.contains_key(&file.id))
        {
            self.show_chat_error(ui_text!("workspace.attachment.blocked.busy"), cx);
            return None;
        }
        self.attachment_request = self.attachment_request.wrapping_add(1);
        self.reading_attachment = true;
        self.refresh_composer(window, cx);
        Some((self.session_request, self.attachment_request))
    }

    pub(super) fn handle_blocked_attachment(
        &mut self,
        reason: AttachmentBlockReason,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match reason {
            AttachmentBlockReason::NoProvider => {
                self.open_add_provider(window, cx);
            }
            AttachmentBlockReason::ModelUnselected => {
                self.open_settings(SettingsSection::Models, window, cx);
            }
            AttachmentBlockReason::ReauthRequired => {
                if let Some(pid) = self.reauth_provider_id.clone() {
                    self.open_provider_settings(&pid, window, cx);
                } else {
                    self.open_settings(SettingsSection::Providers, window, cx);
                }
            }
            AttachmentBlockReason::LearnModeUnsupported => {
                self.show_chat_error(ui_text!("workspace.attachment.blocked.learn_mode"), cx);
            }
            AttachmentBlockReason::UnsupportedImage => {
                self.show_chat_error(
                    ui_text!("workspace.attachment.blocked.unsupported_image"),
                    cx,
                );
            }
            AttachmentBlockReason::UnsupportedPdf => {
                self.show_chat_error(ui_text!("workspace.attachment.blocked.unsupported_pdf"), cx);
            }
        }
    }

    pub(super) fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_attachment(Picker::Available, window, cx);
    }

    pub(super) fn pick_attachment(
        &mut self,
        picker: Picker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = self.mode;
        let setup_state = self.setup_state(mode);
        let support_all = self.composer.read(cx).attachment_support();
        let (image, pdf) = support_all;
        let support = match picker {
            Picker::Available => (image, pdf),
            Picker::Pdf => (false, pdf),
            Picker::Image => (image, false),
        };
        if support == (false, false) {
            let reason = match decide_attachment_dispatch(
                mode,
                matches!(picker, Picker::Pdf),
                &setup_state,
                support_all,
            ) {
                AttachmentDispatch::Blocked(reason) => reason,
                _ => AttachmentBlockReason::UnsupportedImage,
            };
            self.handle_blocked_attachment(reason, window, cx);
            return;
        }
        let Some(request) = self.begin_attachment(window, cx) else {
            return;
        };
        let runtime = self.services.runtime.clone();
        let dialog = file_dialog(window, support);
        cx.spawn_in(window, async move |this, cx| {
            let file = pick(dialog, &runtime, mode, support).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_attachment(request, mode, file, window, cx);
            });
        })
        .detach();
    }

    pub(super) fn attach_from_paths(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(first) = paths
            .paths()
            .iter()
            .find(|path| path_mime(path).is_some())
            .cloned()
        else {
            self.show_chat_error(
                ui_text!("workspace.attachment.load_path.file_attachment_error"),
                cx,
            );
            return;
        };
        let mode = self.mode;
        let is_pdf = path_mime(&first) == Some("application/pdf");
        let setup_state = self.setup_state(mode);
        let support = self.composer.read(cx).attachment_support();
        if let AttachmentDispatch::Blocked(reason) =
            decide_attachment_dispatch(mode, is_pdf, &setup_state, support)
        {
            self.handle_blocked_attachment(reason, window, cx);
            return;
        }
        let Some(request) = self.begin_attachment(window, cx) else {
            return;
        };
        let task = self
            .services
            .runtime
            .spawn_blocking(move || load_path(&first, mode));
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.to_string())).map(Some);
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_attachment(request, mode, result, window, cx);
            });
        })
        .detach();
    }

    pub(super) fn paste_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let image = cx.read_from_clipboard().and_then(|item| {
            item.into_entries().find_map(|entry| match entry {
                ClipboardEntry::Image(image) => Some(image),
                _ => None,
            })
        });
        let Some(image) = image else {
            self.show_chat_error(
                ui_text!("workspace.attachment.paste_image.clipboard_image"),
                cx,
            );
            return;
        };
        self.attach_clipboard_image(image, window, cx);
    }

    pub(super) fn attach_clipboard_image(
        &mut self,
        image: gpui_kit::Image,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = self.mode;
        let setup_state = self.setup_state(mode);
        let support = self.composer.read(cx).attachment_support();
        if let AttachmentDispatch::Blocked(reason) =
            decide_attachment_dispatch(mode, false, &setup_state, support)
        {
            self.handle_blocked_attachment(reason, window, cx);
            return;
        }
        let Some(request) = self.begin_attachment(window, cx) else {
            return;
        };
        let result = from_clipboard_image(image).map(Some);
        self.finish_attachment(request, mode, result, window, cx);
    }

    fn finish_attachment(
        &mut self,
        request: (u64, u64),
        mode: Mode,
        result: Result<Option<Attachment>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (self.session_request, self.attachment_request) != request {
            return;
        }
        self.reading_attachment = false;
        match result {
            Ok(Some(file)) if self.mode == mode => {
                let is_pdf = file.is_pdf();
                let setup_state = self.setup_state(mode);
                // Refresh before reading support because `reading_attachment` just flipped to false.
                self.refresh_composer(window, cx);
                let support = self.composer.read(cx).attachment_support();
                match decide_attachment_dispatch(mode, is_pdf, &setup_state, support) {
                    AttachmentDispatch::TranslateImmediately => {
                        self.attachment = Some(file);
                        self.send_attachment(window, cx);
                    }
                    AttachmentDispatch::StageInComposer => {
                        self.attachment = Some(file);
                        self.refresh_composer(window, cx);
                    }
                    AttachmentDispatch::Blocked(reason) => {
                        self.handle_blocked_attachment(reason, window, cx);
                        return;
                    }
                }
                self.composer
                    .update(cx, |composer, cx| composer.focus(window, cx));
            }
            Err(error) if self.mode == mode => {
                self.show_chat_error(error, cx);
            }
            _ => {}
        }
        self.refresh_composer(window, cx);
    }
}

pub(super) fn is_supported_attachment_path(path: &Path) -> bool {
    path_mime(path).is_some()
}

pub(super) fn accepts_drop(path: &Path, (image, pdf): (bool, bool)) -> bool {
    match path_mime(path) {
        Some("application/pdf") => pdf,
        Some(_) => image,
        None => false,
    }
}

pub(super) fn file_drop_overlay(mode: Mode, support: (bool, bool), palette: &ThemePalette) -> Div {
    let verb = if mode == Mode::Translate {
        ui_text!("common.translate")
    } else {
        ui_text!("workspace.attachment.file_drop_overlay.attachment")
    };
    let overlays = [
        (
            (true, false),
            I::Image,
            ui_text!("workspace.attachment.images"),
        ),
        ((false, true), I::FilePdf, "PDF"),
        (
            (true, true),
            I::UploadSimple,
            ui_text!("workspace.attachment.files"),
        ),
    ];
    div().absolute().inset_0().children(
        overlays
            .into_iter()
            .filter(|(kind, _, _)| (!kind.0 || support.0) && (!kind.1 || support.1))
            .map(|(kind, glyph, label)| {
                div()
                    .absolute()
                    .inset_0()
                    .p(px(12.))
                    .opacity(0.0)
                    .drag_over::<ExternalPaths>(move |style, files, _, _| {
                        let mut present = (false, false);
                        for path in files.paths() {
                            present.0 |= support.0 && accepts_drop(path, (true, false));
                            present.1 |= support.1 && accepts_drop(path, (false, true));
                            if present == support {
                                break;
                            }
                        }
                        if present == kind {
                            style.opacity(1.0)
                        } else {
                            style
                        }
                    })
                    .bg(rgba_alpha(palette.content, 0.90))
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(16.))
                            .rounded(px(18.))
                            .border_2()
                            .border_dashed()
                            .border_color(rgba_alpha(palette.primary, 0.55))
                            .bg(rgba_alpha(palette.primary, 0.05))
                            .child(
                                div()
                                    .text_color(rgb(palette.primary.rgb()))
                                    .child(icon_weighted(glyph, 48., PhosphorWeight::Light)),
                            )
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(palette.foreground.rgb()))
                                    .child(ui_fmt!(
                                        "workspace.attachment.file_drop_overlay.label",
                                        label = label,
                                        verb = verb
                                    )),
                            ),
                    )
            }),
    )
}

const MAX_IMAGE: u64 = 10 * 1024 * 1024;
const MAX_PDF: u64 = 100 * 1024 * 1024;

pub struct Attachment {
    pub name: String,
    mime: &'static str,
    bytes: Vec<u8>,
}

pub struct TurnResult {
    pub mode: Mode,
    pub reply: Value,
    pub model_ref: Option<String>,
    pub switch_ui_mode: bool,
}

impl From<RunTurnOutput> for TurnResult {
    fn from(output: RunTurnOutput) -> Self {
        Self {
            mode: crate::turn_config::mode(output.resolved_mode),
            reply: serde_json::to_value(output.reply).unwrap_or_default(),
            model_ref: Some(output.model_ref),
            switch_ui_mode: output.switch_ui_mode,
        }
    }
}

fn file_dialog(window: &Window, (image, pdf): (bool, bool)) -> rfd::AsyncFileDialog {
    let dialog = rfd::AsyncFileDialog::new()
        .set_parent(window)
        .set_title(ui_text!("workspace.attachment.attach_file"));
    let dialog = if image && pdf {
        dialog.add_filter(
            ui_text!("workspace.attachment.file_dialog.pdf_image"),
            &["pdf", "png", "jpg", "jpeg", "webp", "gif"],
        )
    } else {
        dialog
    };
    let dialog = if pdf {
        dialog.add_filter("PDF", &["pdf"])
    } else {
        dialog
    };
    if image {
        dialog.add_filter(
            ui_text!("workspace.attachment.images"),
            &["png", "jpg", "jpeg", "webp", "gif"],
        )
    } else {
        dialog
    }
}

async fn pick(
    dialog: rfd::AsyncFileDialog,
    runtime: &tokio::runtime::Handle,
    mode: Mode,
    support: (bool, bool),
) -> Result<Option<Attachment>, String> {
    let Some(file) = dialog.pick_file().await else {
        return Ok(None);
    };
    let path = file.path().to_owned();
    if !accepts_drop(&path, support) {
        return Err(ui_text!("workspace.attachment.load_path.file_attachment_error").into());
    }
    runtime
        .spawn_blocking(move || load_path(&path, mode))
        .await
        .map_err(|err| err.to_string())?
        .map(Some)
}

fn path_mime(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "pdf" => Some("application/pdf"),
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

fn load_path(path: &Path, mode: Mode) -> Result<Attachment, String> {
    let mime = path_mime(path)
        .filter(|mime| *mime != "application/pdf" || mode == Mode::Translate)
        .ok_or_else(|| {
            ui_text!("workspace.attachment.load_path.file_attachment_error").to_owned()
        })?;
    let limit = if mime == "application/pdf" {
        MAX_PDF
    } else {
        MAX_IMAGE
    };
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(ui_text!("workspace.attachment.load_path.attachment_file"))
        .to_owned();
    let size = file.metadata().map_err(|error| error.to_string())?.len();
    if size > limit {
        return Err(ui_fmt!(
            "workspace.attachment.load_path.file_select_required",
            limit / (1024 * 1024)
        ));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    use std::io::Read as _;
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(ui_text!("workspace.attachment.load_path.file_read_size").into());
    }
    Ok(Attachment { name, mime, bytes })
}

fn from_clipboard_image(image: gpui_kit::Image) -> Result<Attachment, String> {
    let (name, mime, bytes) = match image.format {
        ImageFormat::Png => ("clipboard.png".to_owned(), "image/png", image.bytes),
        ImageFormat::Jpeg => ("clipboard.jpg".to_owned(), "image/jpeg", image.bytes),
        ImageFormat::Webp => ("clipboard.webp".to_owned(), "image/webp", image.bytes),
        ImageFormat::Gif => ("clipboard.gif".to_owned(), "image/gif", image.bytes),
        _ => {
            let decoded = image::load_from_memory(&image.bytes).map_err(|_| {
                ui_text!("workspace.attachment.from_clipboard_image.clipboard_image_load_error")
                    .to_owned()
            })?;
            let mut png = std::io::Cursor::new(Vec::new());
            decoded
                .write_to(&mut png, image::ImageFormat::Png)
                .map_err(|error| error.to_string())?;
            ("clipboard.png".to_owned(), "image/png", png.into_inner())
        }
    };
    if bytes.is_empty() {
        return Err(ui_text!("workspace.attachment.paste_image.clipboard_image").into());
    }
    if bytes.len() as u64 > MAX_IMAGE {
        return Err(ui_fmt!(
            "workspace.attachment.from_clipboard_image.image_select_required",
            MAX_IMAGE / (1024 * 1024)
        ));
    }
    Ok(Attachment { name, mime, bytes })
}

/// Use the encoded history payload for the request too. Retried images still
/// go through the same validation and localized errors as the original loader.
pub(super) fn image_input(
    metadata: &Value,
    retrying: bool,
) -> Result<mumo_core::byok::AttachmentInput, String> {
    if retrying {
        if !matches!(
            metadata["mimeType"].as_str(),
            Some("image/png" | "image/jpeg" | "image/webp" | "image/gif")
        ) {
            return Err(ui_text!("workspace.attachment.from_saved.attachment_file_error").into());
        }
        let data = metadata["data"]
            .as_str()
            .ok_or(ui_text!("workspace.attachment.from_saved.image_error"))?;
        STANDARD.decode(data).map_err(|error| {
            ui_fmt!(
                "workspace.attachment.from_saved.image_load_error",
                error = error
            )
        })?;
    }
    serde_json::from_value(metadata.clone())
        .map_err(|_| ui_text!("workspace.attachment.from_saved.image_error").into())
}

pub(super) const PDF_OPEN_ERROR_PREFIX: &str = "MUMO_PDF_OPEN_ERROR:";

impl Attachment {
    pub(super) fn from_saved_pdf(
        metadata: &Value,
        pdfs: &SessionPdfs,
        location: PdfLocation,
    ) -> Result<Self, String> {
        let name = metadata["name"]
            .as_str()
            .unwrap_or(ui_text!("workspace.attachment.load_path.attachment_file"))
            .to_owned();
        let location = serde_json::from_value(metadata["storage"].clone()).unwrap_or(location);
        let bytes = pdfs.load(&location).map_err(|error| {
            format!(
                "{PDF_OPEN_ERROR_PREFIX}{}",
                ui_fmt!(
                    "workspace.attachment.from_saved.pdf_load_error",
                    error = error
                )
            )
        })?;
        Ok(Self {
            name,
            mime: "application/pdf",
            bytes,
        })
    }

    pub fn is_pdf(&self) -> bool {
        self.mime == "application/pdf"
    }

    pub fn metadata(&self, session_id: &str, message_id: &str) -> Value {
        if self.is_pdf() {
            json!({"name": self.name, "mimeType": self.mime, "size": self.bytes.len(), "storage": {"sessionId": session_id, "messageId": message_id}})
        } else {
            let mut metadata =
                json!({"name": self.name, "mimeType": self.mime, "size": self.bytes.len()});
            metadata["data"] = Value::String(STANDARD.encode(&self.bytes));
            metadata
        }
    }

    pub async fn run_pdf(
        self,
        input: RunTurnInput,
        paths: &AppPaths,
        store: &SessionStore,
        session_id: &str,
        message_id: &str,
        tx: tokio::sync::mpsc::UnboundedSender<TurnEvent>,
    ) -> Result<TurnResult, String> {
        debug_assert!(self.is_pdf());
        let pdfs = store.pdfs().clone();
        let location = PdfLocation {
            session_id: session_id.to_owned(),
            message_id: message_id.to_owned(),
        };
        let document = tokio::task::spawn_blocking(move || {
            let document = PdfDocument::open(self.bytes).map_err(|error| {
                format!(
                    "{PDF_OPEN_ERROR_PREFIX}{}",
                    ui_fmt!("workspace.attachment.run.pdf_error", error = error)
                )
            })?;
            if !document
                .pages()
                .iter()
                .any(|page| page.blocks.iter().any(|block| !block.fixed))
            {
                return Err(format!(
                    "{PDF_OPEN_ERROR_PREFIX}{}",
                    ui_text!("workspace.attachment.run.no_text")
                ));
            }
            pdfs.save(&location, document.original_bytes())
                .map_err(|_| {
                    format!(
                        "{PDF_OPEN_ERROR_PREFIX}{}",
                        ui_text!("workspace.attachment.run.save_failed")
                    )
                })?;
            Ok::<_, String>(document)
        })
        .await
        .map_err(|error| error.to_string())??;
        let cancel = tokio_util::sync::CancellationToken::new();
        let _cancel_on_drop = cancel.clone().drop_guard();
        let reply =
            mumo_core::document::translate(&document, paths, input, &cancel, |completed, total| {
                let _ = tx.send(TurnEvent::DocumentProgress { completed, total });
            })
            .await
            .map_err(|error| error.to_string())?;
        Ok(TurnResult {
            mode: Mode::Translate,
            reply: serde_json::to_value(reply).map_err(|error| error.to_string())?,
            model_ref: None,
            switch_ui_mode: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_requests_reuse_the_saved_payload_and_validate_retries() {
        let file = Attachment {
            name: "test.png".into(),
            mime: "image/png",
            bytes: b"\x89PNG\r\n\x1a\n".to_vec(),
        };
        let mut metadata = file.metadata("session", "message");
        assert_eq!(metadata["data"], "iVBORw0KGgo=");
        assert!(image_input(&metadata, false).is_ok());
        assert!(image_input(&metadata, true).is_ok());
        metadata["data"] = json!("!!!");
        assert!(image_input(&metadata, true).is_err());
    }

    #[test]
    fn pdf_metadata_uses_the_session_storage_reference() {
        let attachment = Attachment {
            name: "source.pdf".into(),
            mime: "application/pdf",
            bytes: b"%PDF-1.4".to_vec(),
        };
        let metadata = attachment.metadata("session", "message");
        let location: PdfLocation = serde_json::from_value(metadata["storage"].clone()).unwrap();
        assert_eq!(location.session_id, "session");
        assert_eq!(location.message_id, "message");
    }

    #[test]
    fn unified_attachment_dispatch_rules() {
        let ready = ComposerSetupState::Ready;
        // Translate mode: both images and PDFs start translation immediately once.
        assert_eq!(
            decide_attachment_dispatch(Mode::Translate, false, &ready, (true, true)),
            AttachmentDispatch::TranslateImmediately
        );
        assert_eq!(
            decide_attachment_dispatch(Mode::Translate, true, &ready, (false, true)),
            AttachmentDispatch::TranslateImmediately
        );
        // Talk mode: images are staged in composer waiting for Send; PDFs are unsupported.
        assert_eq!(
            decide_attachment_dispatch(Mode::Talk, false, &ready, (true, false)),
            AttachmentDispatch::StageInComposer
        );
        assert_eq!(
            decide_attachment_dispatch(Mode::Talk, true, &ready, (true, false)),
            AttachmentDispatch::Blocked(AttachmentBlockReason::UnsupportedPdf)
        );
        // Learn mode: attachments are blocked.
        assert_eq!(
            decide_attachment_dispatch(Mode::Learn, false, &ready, (false, false)),
            AttachmentDispatch::Blocked(AttachmentBlockReason::LearnModeUnsupported)
        );
        // Unconfigured / reauth / unsupported model: never sends.
        assert_eq!(
            decide_attachment_dispatch(
                Mode::Translate,
                false,
                &ComposerSetupState::NoProvider,
                (false, false)
            ),
            AttachmentDispatch::Blocked(AttachmentBlockReason::NoProvider)
        );
        assert_eq!(
            decide_attachment_dispatch(
                Mode::Translate,
                true,
                &ComposerSetupState::ModelUnselected,
                (false, false)
            ),
            AttachmentDispatch::Blocked(AttachmentBlockReason::ModelUnselected)
        );
        assert_eq!(
            decide_attachment_dispatch(
                Mode::Translate,
                false,
                &ComposerSetupState::ReauthRequired {
                    provider_id: "chatgpt-oauth".into()
                },
                (false, false)
            ),
            AttachmentDispatch::Blocked(AttachmentBlockReason::ReauthRequired)
        );
        assert_eq!(
            decide_attachment_dispatch(Mode::Translate, false, &ready, (false, true)),
            AttachmentDispatch::Blocked(AttachmentBlockReason::UnsupportedImage)
        );
    }
}
