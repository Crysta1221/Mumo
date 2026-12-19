//! Attachment payload I/O, persistence metadata, and PDF turn execution.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui_kit::ImageFormat;
use mumo_core::{
    document::PdfDocument,
    harness::{
        stream::TurnEvent,
        types::{RunTurnInput, RunTurnOutput},
    },
    paths::AppPaths,
    storage::{
        Mode, Reply, SessionStore,
        session_pdfs::{PdfLocation, SessionPdfs},
    },
};
use serde_json::{Value, json};
use std::path::Path;

const MAX_IMAGE: u64 = 10 * 1024 * 1024;
const MAX_PDF: u64 = 100 * 1024 * 1024;

pub struct Attachment {
    pub name: String,
    mime: &'static str,
    bytes: Vec<u8>,
}

pub struct TurnResult {
    pub mode: Mode,
    pub reply: Reply,
    pub model_ref: Option<String>,
    pub switch_ui_mode: bool,
}

impl From<RunTurnOutput> for TurnResult {
    fn from(output: RunTurnOutput) -> Self {
        Self {
            mode: crate::turn_config::mode(output.resolved_mode),
            reply: Reply::from_harness(output.reply),
            model_ref: Some(output.model_ref),
            switch_ui_mode: output.switch_ui_mode,
        }
    }
}

pub(super) fn path_mime(path: &Path) -> Option<&'static str> {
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

pub(super) fn load_path(path: &Path, mode: Mode) -> Result<Attachment, String> {
    let mime = path_mime(path)
        .filter(|mime| *mime != "application/pdf" || mode == Mode::Translate)
        .ok_or_else(|| {
            ui_text!("workspace.attachment.file_read.file_attachment_error").to_owned()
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
        .unwrap_or(ui_text!("workspace.attachment.file_read.attachment_file"))
        .to_owned();
    let size = file.metadata().map_err(|error| error.to_string())?.len();
    if size > limit {
        return Err(ui_fmt!(
            "workspace.attachment.file_read.file_select_required",
            limit / (1024 * 1024)
        ));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    use std::io::Read as _;
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(ui_text!("workspace.attachment.file_read.file_read_size").into());
    }
    Ok(Attachment { name, mime, bytes })
}

pub(super) fn from_clipboard_image(image: gpui_kit::Image) -> Result<Attachment, String> {
    let (name, mime, bytes) = match image.format {
        ImageFormat::Png => ("clipboard.png".to_owned(), "image/png", image.bytes),
        ImageFormat::Jpeg => ("clipboard.jpg".to_owned(), "image/jpeg", image.bytes),
        ImageFormat::Webp => ("clipboard.webp".to_owned(), "image/webp", image.bytes),
        ImageFormat::Gif => ("clipboard.gif".to_owned(), "image/gif", image.bytes),
        _ => {
            let decoded = image::load_from_memory(&image.bytes).map_err(|_| {
                ui_text!("workspace.attachment.clipboard_image.clipboard_image_load_error")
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
            "workspace.attachment.clipboard_image.image_select_required",
            MAX_IMAGE / (1024 * 1024)
        ));
    }
    Ok(Attachment { name, mime, bytes })
}

/// Use the encoded history payload for the request too. Retried images still
/// go through the same validation and localized errors as the original loader.
pub(in super::super) fn image_input(
    metadata: &Value,
    retrying: bool,
) -> Result<mumo_core::byok::AttachmentInput, String> {
    if retrying {
        if !matches!(
            metadata["mimeType"].as_str(),
            Some("image/png" | "image/jpeg" | "image/webp" | "image/gif")
        ) {
            return Err(ui_text!("workspace.attachment.saved.attachment_file_error").into());
        }
        let data = metadata["data"]
            .as_str()
            .ok_or(ui_text!("workspace.attachment.saved.image_error"))?;
        STANDARD.decode(data).map_err(|error| {
            ui_fmt!("workspace.attachment.saved.image_load_error", error = error)
        })?;
    }
    serde_json::from_value(metadata.clone())
        .map_err(|_| ui_text!("workspace.attachment.saved.image_error").into())
}

pub(in super::super) const PDF_OPEN_ERROR_PREFIX: &str = "MUMO_PDF_OPEN_ERROR:";

impl Attachment {
    pub(in super::super) fn from_saved_pdf(
        metadata: &Value,
        pdfs: &SessionPdfs,
        location: PdfLocation,
    ) -> Result<Self, String> {
        let name = metadata["name"]
            .as_str()
            .unwrap_or(ui_text!("workspace.attachment.file_read.attachment_file"))
            .to_owned();
        let location = serde_json::from_value(metadata["storage"].clone()).unwrap_or(location);
        let bytes = pdfs.load(&location).map_err(|error| {
            format!(
                "{PDF_OPEN_ERROR_PREFIX}{}",
                ui_fmt!("workspace.attachment.saved.pdf_load_error", error = error)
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
            reply: Reply::from_document(reply).map_err(|error| error.to_string())?,
            model_ref: None,
            switch_ui_mode: false,
        })
    }
}

#[cfg(test)]
mod tests;
