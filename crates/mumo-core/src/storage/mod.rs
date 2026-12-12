pub mod atomic;
pub mod config;
pub mod providers;
pub mod session_pdfs;
pub mod sessions;

pub use config::{SettingsFile, SettingsStore};
pub use providers::{ProviderFile, ProviderStore};
pub use sessions::{ChatMessage, Mode, Session, SessionFile, SessionIndex, SessionStore};

use std::io;

fn invalid_data(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}
