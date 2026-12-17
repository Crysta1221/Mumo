use keyring::Entry;

use super::validate::validate_id;

fn key_entry(id: &str) -> Result<Entry, String> {
    validate_id(id)?;
    Entry::new(crate::byok::KEYRING_SERVICE, &format!("tts/{id}/api-key"))
        .map_err(|_| "tts.credentials".into())
}

pub(super) fn read_key(id: &str) -> Result<Option<String>, String> {
    match key_entry(id)?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err("tts.read_key".into()),
    }
}

pub fn tts_has_key(connection_id: String) -> Result<bool, String> {
    Ok(read_key(&connection_id)?.is_some())
}

/// Restore the masked field only when the user opens the key editor.
/// Background status checks should use `tts_has_key`.
pub fn tts_read_key(connection_id: String) -> Result<Option<String>, String> {
    read_key(&connection_id)
}

pub fn tts_store_key(connection_id: String, key: Option<String>) -> Result<(), String> {
    let entry = key_entry(&connection_id)?;
    let key = key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    match key {
        Some(value) => {
            if value.len() > 4096 || value.chars().any(char::is_control) {
                return Err("tts.invalid_key".into());
            }
            entry.set_password(value).map_err(|_| "tts.save_key".into())
        }
        None => match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("tts.delete_key".into()),
        },
    }
}
