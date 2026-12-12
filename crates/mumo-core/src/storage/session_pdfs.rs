use crate::paths::AppPaths;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf};
use uuid::Uuid;

use super::{atomic, invalid_data};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfLocation {
    pub session_id: String,
    pub message_id: String,
}

#[derive(Clone, Debug)]
pub struct SessionPdfs {
    directory: PathBuf,
}

impl SessionPdfs {
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            directory: paths.sessions_dir().join("pdfs"),
        }
    }

    pub fn save(&self, location: &PdfLocation, bytes: &[u8]) -> io::Result<()> {
        if !is_pdf(bytes) {
            return Err(invalid_data("Attachment does not have a PDF header"));
        }
        atomic::write(&self.path(location)?, bytes)
    }

    pub fn load(&self, location: &PdfLocation) -> io::Result<Vec<u8>> {
        fs::read(self.path(location)?)
    }

    pub fn delete(&self, location: &PdfLocation) -> io::Result<()> {
        atomic::ignore_missing(fs::remove_file(self.path(location)?))
    }

    pub fn delete_session(&self, session_id: &str) -> io::Result<()> {
        atomic::ignore_missing(fs::remove_dir_all(self.session_dir(session_id)?))
    }

    pub fn path(&self, location: &PdfLocation) -> io::Result<PathBuf> {
        let message = parse_id(&location.message_id)?;
        Ok(self
            .session_dir(&location.session_id)?
            .join(format!("{message}.pdf")))
    }

    fn session_dir(&self, session_id: &str) -> io::Result<PathBuf> {
        Ok(self.directory.join(parse_id(session_id)?.to_string()))
    }
}

pub(super) fn parse_id(id: &str) -> io::Result<Uuid> {
    Uuid::try_parse_ascii(id.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Invalid session or message ID"))
}

pub(super) fn is_hyphenated_id(id: &str) -> bool {
    id.len() == 36 && parse_id(id).is_ok()
}

pub(super) fn is_pdf(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(1024)]
        .windows(5)
        .any(|prefix| prefix == b"%PDF-")
}
