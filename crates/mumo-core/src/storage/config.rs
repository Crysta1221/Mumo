use crate::paths::AppPaths;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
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
    snapshot: Mutex<SettingsFile>,
    sender: Option<Sender<Write>>,
    worker: Option<JoinHandle<()>>,
}

enum Write {
    Save(SettingsFile),
    Flush(Sender<io::Result<()>>),
}

impl SettingsStore {
    pub fn open(paths: &AppPaths) -> io::Result<Self> {
        let path = paths.settings_file();
        // Like the previous configurate plugin: a corrupt file must not leave the
        // app silently without persistence, so quarantine it and start from defaults.
        let snapshot = match SettingsFile::load(&path) {
            Ok(file) => file,
            Err(error) => {
                eprintln!(
                    "Could not read {}: {error}; starting from defaults",
                    path.display()
                );
                quarantine(&path);
                SettingsFile::default()
            }
        };
        Self::start(path, snapshot)
    }

    pub fn start(path: PathBuf, snapshot: SettingsFile) -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("mumo-settings".into())
            .spawn(move || write_settings(&path, receiver))?;
        Ok(Self {
            snapshot: Mutex::new(snapshot),
            sender: Some(sender),
            worker: Some(worker),
        })
    }

    pub fn snapshot(&self) -> SettingsFile {
        self.snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn patch(&self, edit: impl FnOnce(&mut SettingsFile)) -> io::Result<()> {
        let mut snapshot = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        let mut updated = snapshot.clone();
        edit(&mut updated);
        self.send(Write::Save(updated.clone()))?;
        *snapshot = updated;
        Ok(())
    }

    pub fn flush(&self) -> io::Result<()> {
        let (sender, receiver) = mpsc::channel();
        self.send(Write::Flush(sender))?;
        receiver.recv().map_err(io::Error::other)?
    }

    fn send(&self, message: Write) -> io::Result<()> {
        self.sender
            .as_ref()
            .ok_or_else(|| io::Error::other("Settings writer is closed"))?
            .send(message)
            .map_err(|_| io::Error::other("Settings writer is closed"))
    }
}

impl Drop for SettingsStore {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn write_settings(path: &Path, receiver: Receiver<Write>) {
    let mut pending = None;
    while let Ok(first) = receiver.recv() {
        for write in std::iter::once(first).chain(receiver.try_iter()) {
            match write {
                Write::Save(file) => pending = Some(file),
                Write::Flush(reply) => {
                    let _ = reply.send(save_pending(path, &mut pending));
                }
            }
        }
        let _ = save_pending(path, &mut pending);
    }
}

fn save_pending(path: &Path, pending: &mut Option<SettingsFile>) -> io::Result<()> {
    if let Some(file) = pending.as_ref() {
        file.save(path)?;
        *pending = None;
    }
    Ok(())
}

/// Moves a corrupt settings file next to itself (`settings.json.broken`) so the
/// user's data stays recoverable while the app continues with defaults.
fn quarantine(path: &Path) {
    let mut backup = path.as_os_str().to_owned();
    backup.push(".broken");
    let backup = PathBuf::from(backup);
    let _ = std::fs::remove_file(&backup);
    let _ = std::fs::rename(path, &backup);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
