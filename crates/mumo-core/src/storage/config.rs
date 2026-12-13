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
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unreadable_or_replaced_settings_block_edits_until_recovered() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(directory.path(), directory.path());
        let path = paths.settings_file();
        let store = SettingsStore::open(&paths).unwrap();
        store.patch(|s| s.theme = "dark".into()).unwrap();
        let original = store.snapshot();
        for bytes in [b"{broken".as_slice(), br#"{"theme":"new"}"#] {
            std::fs::write(&path, bytes).unwrap();
            assert!(
                store
                    .patch_with_cleanup(|s| s.enter_to_send = true, || panic!())
                    .is_err()
            );
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            assert_eq!(store.snapshot(), original);
        }
        original.save(&path).unwrap();
        store.patch(|s| s.enter_to_send = true).unwrap();
        assert!(SettingsFile::load(&path).unwrap().enter_to_send);
    }

    #[test]
    fn repeated_corruption_keeps_both_recovery_files() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(directory.path(), directory.path());
        let path = paths.settings_file();
        for bytes in [b"first", b"other"] {
            atomic::write(&path, bytes).unwrap();
            SettingsStore::open(&paths).unwrap();
        }
        assert_eq!(
            std::fs::read(path.with_extension("json.broken")).unwrap(),
            b"first"
        );
        assert_eq!(
            std::fs::read(path.with_extension("json.broken.1")).unwrap(),
            b"other"
        );
    }

    #[test]
    fn cleanup_error_restores_settings() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let store = SettingsStore::start(path.clone(), SettingsFile::default()).unwrap();
        let result = store.patch_with_cleanup(
            |s| s.theme = "dark".into(),
            || Err(io::Error::other("credentials")),
        );
        assert!(result.is_err());
        assert_eq!(store.snapshot().theme, "system");
        assert_eq!(SettingsFile::load(&path).unwrap(), store.snapshot());
    }

    #[test]
    fn failed_patch_keeps_the_previous_snapshot_and_can_be_retried() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let store = SettingsStore::start(path.clone(), SettingsFile::default()).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(store.patch(|s| s.theme = "dark".into()).is_err());
        assert_eq!(store.snapshot().theme, "system");
        std::fs::remove_dir(&path).unwrap();
        store.patch(|s| s.enter_to_send = true).unwrap();
        let saved = SettingsFile::load(&path).unwrap();
        assert!(saved.enter_to_send);
        assert_eq!(saved.theme, "system");
    }

    #[test]
    fn saves_the_latest_patch_without_losing_unknown_fields() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(directory.path(), directory.path());
        let path = paths.settings_file();
        let original = json!({
            "__configurate_version__": 2,
            "theme": "system",
            "enterToSend": false,
            "translate": {"source": "自動判定", "futureKey": ["one", null]},
            "unknown": {"flag": true}
        });
        atomic::write_json(&path, &original).unwrap();
        let store = SettingsStore::open(&paths).unwrap();
        store.patch(|s| s.theme = "dark".into()).unwrap();
        store.patch(|s| s.enter_to_send = true).unwrap();
        store.flush().unwrap();
        let actual: Value = atomic::read_json(&path).unwrap();
        let mut expected = original;
        expected["theme"] = json!("dark");
        expected["enterToSend"] = json!(true);
        assert_eq!(actual, expected);
    }

    #[test]
    fn recovers_from_a_corrupt_file_without_losing_it() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(directory.path(), directory.path());
        let path = paths.settings_file();
        atomic::write(&path, b"{\"theme\": 42, \"enterToSend\": false,").unwrap();

        let store = SettingsStore::open(&paths).unwrap();
        assert_eq!(store.snapshot(), SettingsFile::default());

        // The broken file is kept next to the settings file for manual recovery.
        let backup = PathBuf::from(path.as_os_str()).with_extension("json.broken");
        assert_eq!(
            std::fs::read_to_string(&backup).unwrap(),
            "{\"theme\": 42, \"enterToSend\": false,"
        );
        assert!(!path.exists());

        // The store stays writable and persists changes on top of the defaults.
        store.patch(|s| s.enter_to_send = true).unwrap();
        store.flush().unwrap();
        let saved: Value = atomic::read_json(&path).unwrap();
        assert_eq!(saved["enterToSend"], json!(true));
    }
}
