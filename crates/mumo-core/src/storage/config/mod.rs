use crate::paths::AppPaths;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

use super::atomic;

mod preferences;
pub use preferences::{
    CommonSettings, LanguagePair, ModeOption, ModeSettings, ModelRole, ModelSettings,
    SnapshotSettings, values,
};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SettingsFile {
    #[serde(rename = "__configurate_version__")]
    pub version: u64,
    pub theme: String,
    pub enter_to_send: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for SettingsFile {
    fn default() -> Self {
        Self {
            version: 1,
            theme: "system".into(),
            enter_to_send: false,
            extra: BTreeMap::new(),
        }
    }
}

impl SettingsFile {
    pub fn load(path: &Path) -> io::Result<Self> {
        match atomic::read_json(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            result => result,
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        atomic::write_json(path, self)
    }
}

pub struct SettingsStore {
    path: PathBuf,
    snapshot: Mutex<SettingsFile>,
}

impl SettingsStore {
    pub fn open(paths: &AppPaths) -> io::Result<Self> {
        let path = paths.settings_file();
        // Like the previous configurate plugin: a corrupt file must not leave the
        // app silently without persistence, so quarantine it and start from defaults.
        let snapshot = match SettingsFile::load(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                eprintln!(
                    "Could not read {}: {error}; starting from defaults",
                    path.display()
                );
                quarantine(&path)?;
                SettingsFile::default()
            }
            Err(error) => return Err(error),
        };
        Self::start(path, snapshot)
    }

    pub fn start(path: PathBuf, snapshot: SettingsFile) -> io::Result<Self> {
        Ok(Self {
            path,
            snapshot: Mutex::new(snapshot),
        })
    }

    pub fn snapshot(&self) -> SettingsFile {
        self.snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn patch(&self, edit: impl FnOnce(&mut SettingsFile)) -> io::Result<()> {
        self.patch_with_cleanup(edit, || Ok(()))
    }

    pub fn patch_with_cleanup(
        &self,
        edit: impl FnOnce(&mut SettingsFile),
        cleanup: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let mut snapshot = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        // Do not replace an unreadable or externally modified settings file.
        if SettingsFile::load(&self.path)? != *snapshot {
            return Err(io::Error::other(
                "Settings changed on disk. Reopen Mumo before saving.",
            ));
        }
        let mut updated = snapshot.clone();
        edit(&mut updated);
        // Publish the snapshot only after the atomic replacement succeeds.
        updated.save(&self.path)?;
        if let Err(error) = cleanup() {
            if let Err(restore) = snapshot.save(&self.path) {
                *snapshot = updated;
                return Err(io::Error::other(format!("{error} (rollback: {restore})")));
            }
            return Err(error);
        }
        *snapshot = updated;
        Ok(())
    }

    pub fn flush(&self) -> io::Result<()> {
        // A concurrent patch holds this lock until its write is durable.
        drop(
            self.snapshot
                .lock()
                .map_err(|_| io::Error::other("Settings lock poisoned"))?,
        );
        Ok(())
    }
}

/// Moves a corrupt settings file next to itself (`settings.json.broken`) so the
/// user's data stays recoverable while the app continues with defaults.
fn quarantine(path: &Path) -> io::Result<()> {
    let mut backup = path.as_os_str().to_owned();
    backup.push(".broken");
    let mut target = PathBuf::from(&backup);
    let mut index = 0;
    while target.try_exists()? {
        index += 1;
        let mut numbered = backup.clone();
        numbered.push(format!(".{index}"));
        target = PathBuf::from(numbered);
    }
    std::fs::rename(path, target)
}

#[cfg(test)]
mod tests;
