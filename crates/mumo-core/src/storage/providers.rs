use crate::paths::AppPaths;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
};

use super::{atomic, invalid_data};

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderFile {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub enabled: bool,
    pub models: Vec<Value>,
    // The legacy provider format writes `apiKey: null`; credentials stay in the keyring.
    #[serde(default, skip_deserializing)]
    api_key: Option<()>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl ProviderFile {
    pub fn new(id: String, name: String, kind: String, base_url: String) -> Self {
        Self {
            id,
            name,
            kind,
            base_url,
            enabled: true,
            ..Self::default()
        }
    }
}

// ProviderStore handles for the same data directory can be opened independently.
static PROVIDER_WRITES: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug)]
pub struct ProviderStore {
    directory: PathBuf,
}

impl ProviderStore {
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            directory: paths.providers_dir(),
        }
    }

    pub fn list_ids(&self) -> io::Result<Vec<String>> {
        let files = match fs::read_dir(&self.directory) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            result => result?,
        };
        let mut ids = Vec::new();
        for file in files {
            let file = file?;
            let name = file.file_name();
            if let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".json"))
                && valid_id(id)
                && file.file_type()?.is_file()
            {
                ids.push(id.to_owned());
            }
        }
        ids.sort();
        Ok(ids)
    }

    pub fn load(&self, id: &str) -> io::Result<ProviderFile> {
        let _guard = PROVIDER_WRITES.lock().unwrap_or_else(|e| e.into_inner());
        self.load_locked(id)
    }

    fn load_locked(&self, id: &str) -> io::Result<ProviderFile> {
        let mut file: ProviderFile = atomic::read_json(&self.path(id)?)?;
        if file.id != id {
            return Err(invalid_data("Provider ID does not match its file name"));
        }
        // Credentials belong to the operating system keyring.
        file.extra.remove("apiKey");
        Ok(file)
    }

    pub fn save(&self, file: &ProviderFile) -> io::Result<()> {
        let _guard = PROVIDER_WRITES
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.save_locked(file)
    }

    /// Saves an editor submission and returns false if the display name is in use.
    pub fn save_with_unique_name(&self, file: &ProviderFile, creating: bool) -> io::Result<bool> {
        let previous = (!creating).then(|| self.load(&file.id)).transpose()?;
        self.save_edit(file, previous.as_ref(), true, || Ok(()))
    }

    /// Refuse stale edits and keep readers out until settings and credentials agree.
    /// The commit callback must not re-enter ProviderStore.
    pub fn save_edit(
        &self,
        file: &ProviderFile,
        previous: Option<&ProviderFile>,
        unique_name: bool,
        commit: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<bool> {
        let _guard = PROVIDER_WRITES.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.path(&file.id)?;
        if let Some(old) = previous {
            if self.load_locked(&file.id)? != *old {
                return Err(io::Error::other("Provider changed during editing"));
            }
        } else if path.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Provider ID is already in use",
            ));
        }
        let name = file.name.trim().to_lowercase();
        if unique_name && previous.is_none_or(|old| old.name.trim().to_lowercase() != name) {
            for id in self.list_ids()? {
                if id == file.id {
                    continue;
                }
                match self.load_locked(&id) {
                    Ok(other) if other.name.trim().to_lowercase() == name => return Ok(false),
                    Ok(_) => {}
                    Err(err)
                        if matches!(
                            err.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                        ) => {}
                    Err(err) => return Err(err),
                }
            }
        }
        self.save_locked(file)?;
        if let Err(error) = commit() {
            let restored = match previous {
                Some(old) => self.save_locked(old),
                None => fs::remove_file(path),
            };
            if let Err(restore) = restored {
                return Err(io::Error::other(format!("{error} (rollback: {restore})")));
            }
            return Err(error);
        }
        Ok(true)
    }

    pub fn check_current(&self, expected: &ProviderFile) -> io::Result<()> {
        if self.load(&expected.id)? != *expected {
            return Err(io::Error::other("Provider changed during editing"));
        }
        Ok(())
    }

    pub fn save_if_current(&self, file: &ProviderFile, previous: &ProviderFile) -> io::Result<()> {
        self.save_edit(file, Some(previous), false, || Ok(()))
            .map(|_| ())
    }

    /// Installs a refreshed catalog only while the provider still matches the
    /// configuration used for the network request.
    pub fn replace_models_if_unchanged(
        &self,
        previous: &ProviderFile,
        models: Vec<Value>,
    ) -> io::Result<bool> {
        let _guard = PROVIDER_WRITES
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut current = match self.load_locked(&previous.id) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        if current != *previous || current.models == models {
            return Ok(false);
        }
        current.models = models;
        self.save_locked(&current)?;
        Ok(true)
    }

    fn save_locked(&self, file: &ProviderFile) -> io::Result<()> {
        let mut file = file.clone();
        file.extra.remove("apiKey");
        atomic::write_json(&self.path(&file.id)?, &file)
    }

    pub fn delete(&self, id: &str) -> io::Result<()> {
        let _guard = PROVIDER_WRITES
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        atomic::ignore_missing(fs::remove_file(self.path(id)?))
    }

    /// Keep the provider available for retry if credential cleanup fails.
    pub fn delete_with_cleanup(
        &self,
        id: &str,
        cleanup: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let _guard = PROVIDER_WRITES
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let file = self.load_locked(id)?;
        fs::remove_file(self.path(id)?)?;
        if let Err(error) = cleanup() {
            self.save_locked(&file)?;
            return Err(error);
        }
        Ok(())
    }

    fn path(&self, id: &str) -> io::Result<PathBuf> {
        if !valid_id(id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid provider ID",
            ));
        }
        Ok(self.directory.join(format!("{id}.json")))
    }
}

fn valid_id(id: &str) -> bool {
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    {
        return false;
    }
    // Windows interprets these basenames as devices even with a file extension.
    let name = id.to_ascii_uppercase();
    !matches!(name.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(name.len() == 4
            && (name.starts_with("COM") || name.starts_with("LPT"))
            && name.as_bytes()[3].is_ascii_digit())
        && Path::new(id).file_name().is_some()
}

#[cfg(test)]
mod tests;
