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
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn failed_provider_edits_preserve_files_and_skip_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProviderStore::new(&AppPaths::new(dir.path(), dir.path()));
        let old = ProviderFile::new("p".into(), "Demo".into(), "gemini".into(), "old".into());
        let mut edit = old.clone();
        edit.base_url = "new".into();
        let fail = || Err(io::Error::other("key unavailable"));
        assert!(store.save_edit(&edit, None, true, fail).is_err());
        assert!(store.list_ids().unwrap().is_empty());
        store.save(&old).unwrap();
        assert!(store.save_edit(&edit, Some(&old), true, fail).is_err());
        assert_eq!(store.load("p").unwrap(), old);
        store.save_if_current(&edit, &old).unwrap();
        let reject =
            || store.save_edit(&edit, Some(&old), true, || panic!("unexpected key update"));
        assert!(reject().is_err());
        assert_eq!(store.load("p").unwrap(), edit);
        let path = store.path("p").unwrap();
        fs::write(&path, b"{broken").unwrap();
        assert!(reject().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{broken");
        fs::remove_file(&path).unwrap();
        assert!(reject().is_err());
        assert!(!path.exists());
    }

    #[test]
    fn failed_cleanup_restores_the_provider_for_retry() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProviderStore::new(&AppPaths::new(dir.path(), dir.path()));
        let provider = ProviderFile::new(
            "demo".into(),
            "Example".into(),
            "gemini".into(),
            String::new(),
        );
        store.save(&provider).unwrap();
        assert!(
            store
                .delete_with_cleanup("demo", || Err(io::Error::other("keyring unavailable")))
                .is_err()
        );
        assert_eq!(store.load("demo").unwrap(), provider);
        store.delete_with_cleanup("demo", || Ok(())).unwrap();
        assert!(store.list_ids().unwrap().is_empty());
        assert!(
            store
                .delete_with_cleanup("demo", || panic!("must not touch credentials"))
                .is_err()
        );
    }

    #[test]
    fn editor_rejects_duplicate_names_without_overwriting_providers() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(directory.path(), directory.path());
        let store = ProviderStore::new(&paths);
        let provider = ProviderFile::new(
            "first".into(),
            "Example".into(),
            "openai".into(),
            String::new(),
        );
        store.save(&provider).unwrap();
        let mut other = ProviderFile {
            id: "second".into(),
            name: " example ".into(),
            ..provider.clone()
        };
        assert!(!store.save_with_unique_name(&other, true).unwrap());
        assert_eq!(store.list_ids().unwrap(), ["first"]);

        store.save(&other).unwrap();
        other.enabled = false;
        assert!(store.save_with_unique_name(&other, false).unwrap());
        other.name = "Distinct".into();
        assert!(store.save_with_unique_name(&other, false).unwrap());
        let mut renamed = provider.clone();
        renamed.name = "distinct".into();
        assert!(!store.save_with_unique_name(&renamed, false).unwrap());
        assert_eq!(store.load("first").unwrap(), provider);
        assert_eq!(store.load("second").unwrap(), other);
    }

    #[test]
    fn a_stale_catalog_cannot_overwrite_or_recreate_a_provider() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(directory.path(), directory.path());
        let store = ProviderStore::new(&paths);
        let provider = ProviderFile::new(
            "example".into(),
            "Example".into(),
            "openai".into(),
            "https://example.com".into(),
        );
        store.save(&provider).unwrap();

        let refreshed = vec![serde_json::json!({"id": "new-model"})];
        assert!(
            store
                .replace_models_if_unchanged(&provider, refreshed.clone())
                .unwrap()
        );
        let previous = store.load("example").unwrap();
        let mut edited = previous.clone();
        edited.enabled = false;
        store.save(&edited).unwrap();

        assert!(
            !store
                .replace_models_if_unchanged(&previous, Vec::new())
                .unwrap()
        );
        assert_eq!(store.load("example").unwrap(), edited);
        store.delete("example").unwrap();
        assert!(
            !store
                .replace_models_if_unchanged(&edited, refreshed)
                .unwrap()
        );
        assert!(store.list_ids().unwrap().is_empty());
    }

    #[test]
    fn preserves_provider_metadata_and_keeps_credentials_out_of_json() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(directory.path(), directory.path());
        let store = ProviderStore::new(&paths);
        let path = paths.providers_dir().join("openai.json");
        let mut original = json!({
            "id": "openai",
            "name": "OpenAI",
            "kind": "openai",
            "baseUrl": "https://api.openai.com/v1",
            "enabled": true,
            "models": [{"id": "model", "contextWindow": null, "futureDetail": "keep"}],
            "apiKey": null,
            "futureDetail": {"include": true}
        });
        atomic::write_json(&path, &original).unwrap();
        let provider = store.load("openai").unwrap();
        store.save(&provider).unwrap();
        assert_eq!(atomic::read_json::<Value>(&path).unwrap(), original);
        original["apiKey"] = json!("secret");
        atomic::write_json(&path, &original).unwrap();
        store.save(&store.load("openai").unwrap()).unwrap();
        assert_eq!(
            atomic::read_json::<Value>(&path).unwrap()["apiKey"],
            Value::Null
        );
        assert!(store.load("../openai").is_err());
    }
}
