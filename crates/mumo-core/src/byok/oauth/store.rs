#[cfg(windows)]
use std::path::{Path, PathBuf};

use keyring::Entry;
#[cfg(windows)]
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::byok::types::{ERROR_PREFIX_OAUTH_SAVE_FAILED, tag_error};

use super::types::{OAuthCredentialRecord, OAuthStatus};
use super::validate_provider_id;

const KEYRING_OAUTH_ENTRY_ID: &str = "oauth-credentials";
const KEYRING_HOST_ID_USER: &str = "mumo-oauth/ext-agent-host-id";
#[cfg(windows)]
const DPAPI_OAUTH_ENTROPY: &[u8] = b"mumo-chatgpt-oauth-v1";
#[cfg(windows)]
const DPAPI_DIR_NAME: &str = "oauth";

fn oauth_keyring_entry(provider_id: &str) -> Result<Entry, String> {
    let id = validate_provider_id(provider_id)?;
    let user = format!("{id}/{KEYRING_OAUTH_ENTRY_ID}");
    Entry::new(crate::byok::KEYRING_SERVICE, &user)
        .map_err(|e| format!("キーリングへのアクセスに失敗しました: {e}"))
}

fn host_id_keyring_entry() -> Result<Entry, String> {
    Entry::new(crate::byok::KEYRING_SERVICE, KEYRING_HOST_ID_USER)
        .map_err(|e| format!("キーリングへのアクセスに失敗しました: {e}"))
}

pub(super) fn load_or_create_host_id() -> Result<String, String> {
    let entry = host_id_keyring_entry()?;
    match entry.get_password() {
        Ok(existing) if !existing.trim().is_empty() => Ok(existing.trim().to_owned()),
        Ok(_) | Err(keyring::Error::NoEntry) => {
            let host_id = format!("urn:uuid:{}", Uuid::new_v4());
            entry
                .set_password(&host_id)
                .map_err(|e| format!("ホストIDの保存に失敗しました: {e}"))?;
            Ok(host_id)
        }
        Err(e) => Err(format!("ホストIDの読み込みに失敗しました: {e}")),
    }
}

// ---------------------------------------------------------------------------
// Storage: Windows DPAPI encrypted atomic file (+ safe legacy keyring migration)
//          Non-Windows continues using OS keyring.
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod win_dpapi {
    use std::ptr;

    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    use windows::core::PCWSTR;

    use super::DPAPI_OAUTH_ENTROPY;

    pub(super) fn protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
        let len = u32::try_from(plaintext.len())
            .map_err(|_| "資格情報データが大きすぎます。".to_string())?;
        let mut entropy_buf = DPAPI_OAUTH_ENTROPY.to_vec();
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: len,
            pbData: plaintext.as_ptr().cast_mut(),
        };
        let entropy = CRYPT_INTEGER_BLOB {
            cbData: entropy_buf.len() as u32,
            pbData: entropy_buf.as_mut_ptr(),
        };
        let mut data_out = CRYPT_INTEGER_BLOB::default();
        // Per-user DPAPI encryption (no CRYPTPROTECT_LOCAL_MACHINE) with UI disabled.
        unsafe {
            CryptProtectData(
                &data_in,
                PCWSTR::null(),
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut data_out,
            )
        }
        .map_err(|e| format!("DPAPI による資格情報の暗号化に失敗しました: {e}"))?;

        let result = if data_out.pbData.is_null() || data_out.cbData == 0 {
            Vec::new()
        } else {
            unsafe {
                std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize).to_vec()
            }
        };
        if !data_out.pbData.is_null() {
            unsafe {
                let _ = LocalFree(Some(HLOCAL(data_out.pbData.cast())));
            }
        }
        Ok(result)
    }

    pub(super) fn unprotect(ciphertext: &[u8]) -> Result<Vec<u8>, String> {
        let len = u32::try_from(ciphertext.len())
            .map_err(|_| "暗号化資格情報データが大きすぎます。".to_string())?;
        let mut entropy_buf = DPAPI_OAUTH_ENTROPY.to_vec();
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: len,
            pbData: ciphertext.as_ptr().cast_mut(),
        };
        let entropy = CRYPT_INTEGER_BLOB {
            cbData: entropy_buf.len() as u32,
            pbData: entropy_buf.as_mut_ptr(),
        };
        let mut data_out = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptUnprotectData(
                &data_in,
                None,
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut data_out,
            )
        }
        .map_err(|e| format!("DPAPI による資格情報の復号に失敗しました: {e}"))?;

        let result = if data_out.pbData.is_null() || data_out.cbData == 0 {
            Vec::new()
        } else {
            unsafe {
                let slice = std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize);
                let vec = slice.to_vec();
                // Zero the DPAPI-allocated buffer before releasing it.
                ptr::write_bytes(data_out.pbData, 0, data_out.cbData as usize);
                vec
            }
        };
        if !data_out.pbData.is_null() {
            unsafe {
                let _ = LocalFree(Some(HLOCAL(data_out.pbData.cast())));
            }
        }
        Ok(result)
    }
}

#[cfg(windows)]
fn default_dpapi_dir() -> Result<PathBuf, String> {
    let paths = crate::paths::AppPaths::discover()
        .ok_or_else(|| "ユーザーデータ保存先ディレクトリを特定できませんでした。".to_string())?;
    Ok(paths.local_data_dir.join(DPAPI_DIR_NAME))
}

#[cfg(windows)]
pub(super) fn dpapi_record_path(dir: &Path, provider_id: &str) -> Result<PathBuf, String> {
    let id = validate_provider_id(provider_id)?;
    let hash = crate::storage::atomic::hex_lower(&Sha256::digest(id.as_bytes()));
    Ok(dir.join(format!("{hash}.dpapi")))
}

#[cfg(windows)]
fn zero_bytes(buf: &mut [u8]) {
    // Use volatile writes so the compiler cannot optimize away secret zeroization.
    for byte in buf.iter_mut() {
        unsafe {
            std::ptr::write_volatile(byte, 0);
        }
    }
}

#[cfg(windows)]
pub(super) fn read_dpapi_record_from_dir(
    dir: &Path,
    provider_id: &str,
) -> Result<Option<OAuthCredentialRecord>, String> {
    let path = dpapi_record_path(dir, provider_id)?;
    let encrypted = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(format!(
                "OAuth 資格情報ファイルの読み込みに失敗しました: {e}"
            ));
        }
    };
    let mut plaintext = win_dpapi::unprotect(&encrypted)?;
    let parsed = serde_json::from_slice::<OAuthCredentialRecord>(&plaintext)
        .map(Some)
        .map_err(|_| "OAuth 資格情報の復号データの解析に失敗しました。".to_string());
    zero_bytes(&mut plaintext);
    parsed
}

#[cfg(windows)]
pub(super) fn store_dpapi_record_in_dir(
    dir: &Path,
    provider_id: &str,
    record: &OAuthCredentialRecord,
) -> Result<(), String> {
    let path = dpapi_record_path(dir, provider_id)?;
    let mut plaintext = serde_json::to_vec(record).map_err(|_| {
        tag_error(
            ERROR_PREFIX_OAUTH_SAVE_FAILED,
            "OAuth 資格情報のシリアライズに失敗しました。",
        )
    })?;
    let encrypted_res = win_dpapi::protect(&plaintext).map_err(|e| {
        tag_error(
            ERROR_PREFIX_OAUTH_SAVE_FAILED,
            format!("OAuth 資格情報の暗号化に失敗しました: {e}"),
        )
    });
    zero_bytes(&mut plaintext);
    let encrypted = encrypted_res?;
    crate::storage::atomic::write(&path, &encrypted).map_err(|e| {
        tag_error(
            ERROR_PREFIX_OAUTH_SAVE_FAILED,
            format!("OAuth 資格情報の保存に失敗しました: {e}"),
        )
    })?;
    // Read back and verify the saved DPAPI record before treating the write as committed.
    let verified = read_dpapi_record_from_dir(dir, provider_id).map_err(|e| {
        tag_error(
            ERROR_PREFIX_OAUTH_SAVE_FAILED,
            format!("保存した OAuth 資格情報の検証に失敗しました: {e}"),
        )
    })?;
    let Some(verified) = verified else {
        return Err(tag_error(
            ERROR_PREFIX_OAUTH_SAVE_FAILED,
            "保存した OAuth 資格情報の検証に失敗しました。",
        ));
    };
    if verified.client_id != record.client_id
        || verified.subject != record.subject
        || verified.access_token != record.access_token
        || verified.refresh_token != record.refresh_token
    {
        return Err(tag_error(
            ERROR_PREFIX_OAUTH_SAVE_FAILED,
            "保存した OAuth 資格情報が一致しませんでした。",
        ));
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn delete_dpapi_record_in_dir(dir: &Path, provider_id: &str) -> Result<(), String> {
    let path = dpapi_record_path(dir, provider_id)?;
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("OAuth 資格情報ファイルの削除に失敗しました: {e}")),
    }
}

fn read_legacy_keyring_record(provider_id: &str) -> Result<Option<OAuthCredentialRecord>, String> {
    let entry = oauth_keyring_entry(provider_id)?;
    match entry.get_password() {
        Ok(raw) => serde_json::from_str::<OAuthCredentialRecord>(&raw)
            .map(Some)
            .map_err(|_| "OAuth 資格情報の読み込みに失敗しました。".to_string()),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("キーリングからの読み込みに失敗しました: {e}")),
    }
}

fn delete_legacy_keyring_record(provider_id: &str) -> Result<(), String> {
    let entry = oauth_keyring_entry(provider_id)?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("OAuth 資格情報の削除に失敗しました: {e}")),
    }
}

/// Migrates a legacy record into the DPAPI directory safely: legacy cleanup runs ONLY after the
/// new DPAPI record is written, read back, and verified. If migration fails, legacy data remains
/// intact and the loaded record is still returned.
#[cfg(windows)]
pub(super) fn migrate_legacy_record_in_dir(
    dir: &Path,
    provider_id: &str,
    legacy: &OAuthCredentialRecord,
    clear_legacy: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    store_dpapi_record_in_dir(dir, provider_id, legacy)?;
    // Only clear legacy storage after DPAPI save + read-back verification succeeded.
    clear_legacy()
}

pub fn read_oauth_record(provider_id: &str) -> Result<Option<OAuthCredentialRecord>, String> {
    let id = validate_provider_id(provider_id)?;
    #[cfg(windows)]
    {
        let dir = default_dpapi_dir()?;
        if let Some(record) = read_dpapi_record_from_dir(&dir, id)? {
            return Ok(Some(record));
        }
        // Fallback to legacy Windows Credential Manager entry and migrate safely.
        if let Some(legacy) = read_legacy_keyring_record(id)? {
            let _ = migrate_legacy_record_in_dir(&dir, id, &legacy, || {
                delete_legacy_keyring_record(id)
            });
            return Ok(Some(legacy));
        }
        Ok(None)
    }
    #[cfg(not(windows))]
    {
        read_legacy_keyring_record(id)
    }
}

pub(super) fn store_oauth_record(
    provider_id: &str,
    record: &OAuthCredentialRecord,
) -> Result<(), String> {
    let id = validate_provider_id(provider_id)?;
    #[cfg(windows)]
    {
        let dir = default_dpapi_dir()?;
        store_dpapi_record_in_dir(&dir, id, record)?;
        // Once the new DPAPI store has been written and read-back verified, remove any stale
        // legacy Credential Manager copy (ignore errors if none exists).
        let _ = delete_legacy_keyring_record(id);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let entry = oauth_keyring_entry(id)?;
        let raw = serde_json::to_string(record).map_err(|_| {
            tag_error(
                ERROR_PREFIX_OAUTH_SAVE_FAILED,
                "OAuth 資格情報のシリアライズに失敗しました。",
            )
        })?;
        entry.set_password(&raw).map_err(|e| {
            tag_error(
                ERROR_PREFIX_OAUTH_SAVE_FAILED,
                format!("OAuth 資格情報の保存に失敗しました: {e}"),
            )
        })
    }
}

pub fn delete_oauth_credentials(provider_id: &str) -> Result<(), String> {
    let id = validate_provider_id(provider_id)?;
    #[cfg(windows)]
    {
        let dir = default_dpapi_dir()?;
        delete_dpapi_record_in_dir(&dir, id)?;
        // Report incomplete removal so the user can retry.
        delete_legacy_keyring_record(id)
    }
    #[cfg(not(windows))]
    {
        delete_legacy_keyring_record(id)
    }
}

pub fn oauth_status(provider_id: &str) -> Result<Option<OAuthStatus>, String> {
    Ok(read_oauth_record(provider_id)?.map(|rec| rec.to_status()))
}
