use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

use serde::{Deserialize, Serialize};

pub const DEFAULT_BACKGROUND_OPACITY: f64 = 0.15;
pub const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "bmp", "avif"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundImageMode {
    #[default]
    Cover,
    Contain,
    Repeat,
}

pub fn sanitize_opacity(opacity: f64) -> f64 {
    if opacity.is_finite() {
        (opacity.clamp(0., 1.) * 100.).round() / 100.
    } else {
        DEFAULT_BACKGROUND_OPACITY
    }
}

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    if !IMAGE_EXTENSIONS
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(extension))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Unsupported background image extension",
        ));
    }
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_IMAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid background image file size",
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES || bytes.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid background image file size",
        ));
    }
    Ok(bytes)
}
