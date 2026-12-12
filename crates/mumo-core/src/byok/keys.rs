use keyring::Entry;

use super::providers;
use super::types::{AuthMode, ProviderKind};

const KEYRING_ENTRY_ID: &str = "api-key";

fn validate_provider_id(provider_id: &str) -> Result<&str, String> {
    let trimmed = provider_id.trim();
    if trimmed.is_empty() {
        return Err("プロバイダーIDが空です。".to_string());
    }
    if trimmed.contains('/') || trimmed.chars().any(char::is_control) {
        return Err("プロバイダーIDに無効な文字が含まれています。".to_string());
    }
    Ok(trimmed)
}

/// Matches `tauri-plugin-configurate`'s OS keyring layout:
/// `service = app identifier`, `user = "{provider_id}/api-key"`.
fn keyring_entry(provider_id: &str) -> Result<Entry, String> {
    let id = validate_provider_id(provider_id)?;
    let service = crate::byok::KEYRING_SERVICE;
    let user = format!("{id}/{KEYRING_ENTRY_ID}");
    Entry::new(service, &user).map_err(|e| format!("キーリングへのアクセスに失敗しました: {e}"))
}

fn read_keyring_api_key(provider_id: &str) -> Result<Option<String>, String> {
    let entry = keyring_entry(provider_id)?;
    match entry.get_password() {
        Ok(secret) => Ok(decode_keyring_api_key(secret)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("キーリングからの読み込みに失敗しました: {e}")),
    }
}

fn decode_keyring_api_key(secret: String) -> Option<String> {
    // Configurate serializes keyring values as JSON, while older entries may be plain strings.
    let key = serde_json::from_str::<String>(&secret).unwrap_or(secret);
    let key = key.trim();
    (!key.is_empty()).then(|| key.to_owned())
}

pub(super) fn resolve_api_key(
    provider_id: &str,
    kind: ProviderKind,
    auth_mode: AuthMode,
    api_key_override: Option<&str>,
) -> Result<Option<String>, String> {
    if auth_mode == AuthMode::None {
        return Ok(None);
    }

    let key = match api_key_override.map(str::trim).filter(|s| !s.is_empty()) {
        Some(override_key) => Some(override_key.to_string()),
        // A draft that is not saved yet has no id and so no keyring entry; keyless kinds still connect.
        None if provider_id.trim().is_empty() => None,
        None => read_keyring_api_key(provider_id)?,
    };

    let requires_key = match auth_mode {
        AuthMode::None => false,
        AuthMode::Default => !providers::key_optional(kind),
        AuthMode::Bearer
        | AuthMode::OAuth
        | AuthMode::XApiKey
        | AuthMode::ApiKey
        | AuthMode::CustomHeader => true,
    };
    if requires_key && key.is_none() {
        return Err("APIキーが設定されていません。".to_string());
    }
    Ok(key)
}

/// Resolves either a stored API key or a live (auto-refreshed) OAuth access token.
pub(super) async fn resolve_auth_secret(
    provider_id: &str,
    kind: ProviderKind,
    auth_mode: AuthMode,
    api_key_override: Option<&str>,
) -> Result<Option<String>, String> {
    if auth_mode == AuthMode::OAuth {
        let token = super::oauth::resolve_oauth_access_token(provider_id).await?;
        return Ok(Some(token));
    }
    resolve_api_key(provider_id, kind, auth_mode, api_key_override)
}

pub async fn byok_has_api_key(provider_id: String) -> Result<bool, String> {
    Ok(read_keyring_api_key(&provider_id)?.is_some())
}

pub async fn byok_read_api_key(provider_id: String) -> Result<Option<String>, String> {
    read_keyring_api_key(&provider_id)
}

/// The legacy client stored provider secrets as JSON strings in this credential.
pub fn byok_store_api_key(provider_id: &str, key: Option<&str>) -> Result<(), String> {
    let entry = keyring_entry(provider_id)?;
    match key.map(str::trim).filter(|key| !key.is_empty()) {
        Some(key) => {
            let secret = serde_json::to_string(key).map_err(|e| e.to_string())?;
            entry
                .set_password(&secret)
                .map_err(|e| format!("APIキーを保存できませんでした: {e}"))
        }
        None => match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("APIキーを削除できませんでした: {e}")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_configurate_and_legacy_api_keys() {
        let key = "AQ.synthetic-provider-key";
        assert_eq!(
            decode_keyring_api_key(serde_json::to_string(key).unwrap()).as_deref(),
            Some(key)
        );
        assert_eq!(
            decode_keyring_api_key(format!(" {key} ")).as_deref(),
            Some(key)
        );
        assert_eq!(decode_keyring_api_key(r#""""#.to_owned()), None);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "uses a temporary Windows credential"]
    fn configurate_keyring_value_round_trips_on_windows() {
        let service = format!("dev.crystaworld.mumo.test.{}", std::process::id());
        let entry = Entry::new(&service, "fixture/api-key").unwrap();
        let key = "AQ.synthetic-provider-key";
        entry
            .set_password(&serde_json::to_string(key).unwrap())
            .unwrap();
        let stored = entry.get_password();
        entry.delete_credential().unwrap();
        assert_eq!(
            decode_keyring_api_key(stored.unwrap()).as_deref(),
            Some(key)
        );
    }
}
