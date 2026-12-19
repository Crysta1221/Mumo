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

mod screen;
mod text;
pub(in super::super) use text::run_text;

pub(super) const TEXT_EXTENSIONS: &[&str] = &[
    "txt",
    "md",
    "mdx",
    "markdown",
    "rst",
    "adoc",
    "log",
    "csv",
    "tsv",
    "json",
    "jsonl",
    "yaml",
    "yml",
    "toml",
    "xml",
    "html",
    "htm",
    "css",
    "ini",
    "srt",
    "vtt",
    "tex",
    "po",
    "sql",
    "rs",
    "js",
    "ts",
    "jsx",
    "tsx",
    "py",
    "java",
    "c",
    "h",
    "cpp",
    "hpp",
    "cs",
    "go",
    "rb",
    "sh",
    "swift",
    "kt",
    "vue",
    "properties",
];
const MAX_IMAGE: u64 = 10 * 1024 * 1024;
const MAX_PDF: u64 = 100 * 1024 * 1024;

pub struct Attachment {
    pub sensitive: bool,
    pub name: String,
    mime: &'static str,
    bytes: Vec<u8>,
    pdf: Option<Box<PdfDocument>>,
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
    let extension = path
        .extension()
        .unwrap_or_default()
        .to_str()?
        .to_ascii_lowercase();
    match extension.as_str() {
        "pdf" => Some("application/pdf"),
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "exe" | "dll" | "com" | "msi" | "bin" | "zip" | "gz" | "rar" | "7z" | "tar" | "bz2"
        | "xz" | "iso" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "rtf"
        | "db" | "sqlite" | "mp3" | "wav" | "mp4" | "mov" | "avi" | "bmp" | "tiff" | "heic"
        | "avif" | "psd" | "lnk" => None,
        _ => Some("text/plain"),
    }
}

pub(super) fn load_path(path: &Path, mode: Mode) -> Result<Attachment, String> {
    let mime = path_mime(path)
        .filter(|mime| mime.starts_with("image/") || mode == Mode::Translate)
        .ok_or_else(unsupported)?;
    let limit = if mime == "text/plain" {
        1024 * 1024
    } else if mime == "application/pdf" {
        MAX_PDF
    } else {
        MAX_IMAGE
    };
    if !path.is_file() {
        return Err(unsupported());
    }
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
    prepare(name, mime, bytes)
}

fn unsupported() -> String {
    ui_text!("workspace.attachment.file_read.file_attachment_error").to_owned()
}

pub(super) fn clipboard_text(text: String) -> Result<Attachment, String> {
    if text.len() > 1024 * 1024 {
        return Err(ui_fmt!(
            "workspace.attachment.file_read.file_select_required",
            1
        ));
    }
    prepare("clipboard.txt".into(), "text/plain", text.into_bytes())
}

fn prepare(name: String, mime: &'static str, mut bytes: Vec<u8>) -> Result<Attachment, String> {
    let mut sensitive = screen::sensitive_name(Path::new(&name));
    let mut pdf = None;
    match mime {
        "text/plain" => sensitive |= text::validate(&mut bytes)?,
        "application/pdf" => {
            if !bytes.starts_with(b"%PDF-") {
                return Err(unsupported());
            }
            let document =
                PdfDocument::open(std::mem::take(&mut bytes)).map_err(|_| unsupported())?;
            for page in document.pages() {
                let text = page
                    .blocks
                    .iter()
                    .map(|block| block.source.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                if screen::sensitive_text(&text) {
                    sensitive = true;
                    break;
                }
            }
            if !document
                .pages()
                .iter()
                .any(|page| page.blocks.iter().any(|block| !block.fixed))
            {
                return Err(ui_text!("workspace.attachment.run.no_text").into());
            }
            pdf = Some(Box::new(document));
        }
        _ => {
            let mut reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
                .with_guessed_format()
                .map_err(|_| unsupported())?;
            if reader.format().is_none_or(|fmt| fmt.to_mime_type() != mime) {
                return Err(unsupported());
            }
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(256 * 1024 * 1024);
            reader.limits(limits);
            reader.decode().map_err(|_| unsupported())?;
        }
    }
    Ok(Attachment {
        sensitive,
        name,
        mime,
        bytes,
        pdf,
    })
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
    prepare(name, mime, bytes)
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
            pdf: None,
            sensitive: false,
        })
    }

    pub fn is_document(&self) -> bool {
        self.is_pdf() || self.mime == "text/plain"
    }

    pub fn text(&self) -> Option<&str> {
        (self.mime == "text/plain")
            .then(|| std::str::from_utf8(&self.bytes).expect("validated text"))
    }

    pub fn is_pdf(&self) -> bool {
        self.mime == "application/pdf"
    }

    pub fn metadata(&self, session_id: &str, message_id: &str) -> Value {
        if let Some(body) = self.text() {
            json!({"name": self.name,"mimeType":self.mime,"size":self.bytes.len(),"large":text::large(body)})
        } else if self.is_pdf() {
            let size = self
                .pdf
                .as_ref()
                .map_or(self.bytes.len(), |pdf| pdf.original_bytes().len());
            json!({"name": self.name, "mimeType": self.mime, "size": size, "storage": {"sessionId": session_id, "messageId": message_id}})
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
            let document = match self.pdf {
                Some(pdf) => *pdf,
                None => PdfDocument::open(self.bytes).map_err(|error| {
                    format!(
                        "{PDF_OPEN_ERROR_PREFIX}{}",
                        ui_fmt!("workspace.attachment.run.pdf_error", error = error)
                    )
                })?,
            };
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
