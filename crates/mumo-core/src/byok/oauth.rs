//! Sign in with ChatGPT (OpenAI OAuth 2.0 + PKCE + Dynamic Agent Registration)
//! for using a user's ChatGPT subscription with the public OpenAI Responses API.

use std::collections::HashMap;
#[cfg(windows)]
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use keyring::Entry;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;

use super::http::build_client;
use super::types::{
    ERROR_PREFIX_OAUTH_REAUTH, ERROR_PREFIX_OAUTH_SAVE_FAILED, OPENAI_OFFICIAL_BASE_URL, tag_error,
};

const QUERY_ENCODE_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

const ISSUER: &str = "https://auth.openai.com";
const AUTHORIZE_ENDPOINT: &str = "https://auth.openai.com/api/accounts/authorize";
const TOKEN_ENDPOINT: &str = "https://auth.openai.com/api/accounts/oauth/token";
const REVOCATION_ENDPOINT: &str = "https://auth.openai.com/api/accounts/oauth/revoke";
const JWKS_URI: &str = "https://auth.openai.com/.well-known/jwks.json";
const RESOURCE_URI: &str = OPENAI_OFFICIAL_BASE_URL;
const DYNAMIC_CLIENT_ID: &str = "dynamic_agent_client";
const AGENT_NAME_HINT: &str = "Mumo";
const CALLBACK_PATH: &str = "/auth/callback";
const REQUIRED_USAGE_SCOPE: &str = "chatgpt.tokens.use.direct";
const SCOPES: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const KEYRING_OAUTH_ENTRY_ID: &str = "oauth-credentials";
const KEYRING_HOST_ID_USER: &str = "mumo-oauth/ext-agent-host-id";
const AUTH_TIMEOUT: Duration = Duration::from_secs(300);
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const REFRESH_LEEWAY_SECS: u64 = 60;
const CLOCK_SKEW_SECS: u64 = 60;
const JWKS_CACHE_TTL_SECS: u64 = 3600;
#[cfg(windows)]
const DPAPI_OAUTH_ENTROPY: &[u8] = b"mumo-chatgpt-oauth-v1";
#[cfg(windows)]
const DPAPI_DIR_NAME: &str = "oauth";

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthCredentialRecord {
    pub issuer: String,
    pub subject: String,
    pub email: Option<String>,
    pub client_id: String,
    pub ext_agent_host_id: String,
    pub id_token: Option<String>,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub expires_at_epoch_secs: u64,
    pub scopes: Vec<String>,
}

/// Custom `Debug` omits all token values so secrets can never leak into logs or panic messages.
impl std::fmt::Debug for OAuthCredentialRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthCredentialRecord")
            .field("issuer", &self.issuer)
            .field("subject", &self.subject)
            .field("email", &self.email)
            .field("client_id", &self.client_id)
            .field("ext_agent_host_id", &self.ext_agent_host_id)
            .field("has_id_token", &self.id_token.is_some())
            .field("has_access_token", &self.access_token.is_some())
            .field("has_refresh_token", &self.refresh_token.is_some())
            .field("expires_at_epoch_secs", &self.expires_at_epoch_secs)
            .field("scopes", &self.scopes)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuthConnectionState {
    NotConnected,
    Connected,
    NeedsReauth,
    PlanUsageDisabled,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OAuthStatus {
    pub connected: bool,
    pub email: Option<String>,
    pub subject: Option<String>,
    pub needs_reauth: bool,
    pub plan_usage_enabled: bool,
}

impl OAuthStatus {
    pub fn state(&self) -> OAuthConnectionState {
        if self.connected {
            OAuthConnectionState::Connected
        } else if self.needs_reauth {
            OAuthConnectionState::NeedsReauth
        } else if self.subject.is_some() && !self.plan_usage_enabled {
            OAuthConnectionState::PlanUsageDisabled
        } else {
            OAuthConnectionState::NotConnected
        }
    }
}

impl OAuthCredentialRecord {
    pub fn has_usage_scope(&self) -> bool {
        self.scopes.iter().any(|scope| scope == REQUIRED_USAGE_SCOPE)
    }

    fn has_refresh_token(&self) -> bool {
        self.refresh_token
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty())
    }

    fn has_non_expired_access_token(&self, now: u64) -> bool {
        self.access_token
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty())
            && (self.expires_at_epoch_secs == 0 || now < self.expires_at_epoch_secs)
    }

    pub fn has_usable_tokens(&self) -> bool {
        self.has_usable_tokens_at(now_epoch_secs())
    }

    fn has_usable_tokens_at(&self, now: u64) -> bool {
        self.has_refresh_token() || self.has_non_expired_access_token(now)
    }

    pub fn is_connected(&self) -> bool {
        self.is_connected_at(now_epoch_secs())
    }

    fn is_connected_at(&self, now: u64) -> bool {
        self.has_usable_tokens_at(now) && self.has_usage_scope()
    }

    pub fn needs_reauth(&self) -> bool {
        self.needs_reauth_at(now_epoch_secs())
    }

    fn needs_reauth_at(&self, now: u64) -> bool {
        !self.client_id.trim().is_empty() && !self.has_usable_tokens_at(now)
    }

    pub fn to_status(&self) -> OAuthStatus {
        self.to_status_at(now_epoch_secs())
    }

    fn to_status_at(&self, now: u64) -> OAuthStatus {
        let plan_usage_enabled = self.has_usage_scope();
        OAuthStatus {
            connected: self.is_connected_at(now),
            email: self.email.clone(),
            subject: (!self.subject.is_empty()).then(|| self.subject.clone()),
            needs_reauth: self.needs_reauth_at(now),
            plan_usage_enabled,
        }
    }
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn validate_provider_id(provider_id: &str) -> Result<&str, String> {
    let trimmed = provider_id.trim();
    if trimmed.is_empty() {
        return Err("プロバイダーIDが空です。".to_string());
    }
    if trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.chars().any(char::is_control)
    {
        return Err("プロバイダーIDに無効な文字が含まれています。".to_string());
    }
    Ok(trimmed)
}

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

fn load_or_create_host_id() -> Result<String, String> {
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
fn dpapi_record_path(dir: &Path, provider_id: &str) -> Result<PathBuf, String> {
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
fn read_dpapi_record_from_dir(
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
fn store_dpapi_record_in_dir(
    dir: &Path,
    provider_id: &str,
    record: &OAuthCredentialRecord,
) -> Result<(), String> {
    let path = dpapi_record_path(dir, provider_id)?;
    let mut plaintext = serde_json::to_vec(record)
        .map_err(|_| tag_error(ERROR_PREFIX_OAUTH_SAVE_FAILED, "OAuth 資格情報のシリアライズに失敗しました。"))?;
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
fn delete_dpapi_record_in_dir(dir: &Path, provider_id: &str) -> Result<(), String> {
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
fn migrate_legacy_record_in_dir(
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

fn store_oauth_record(provider_id: &str, record: &OAuthCredentialRecord) -> Result<(), String> {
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
        // Also clean up any legacy keyring entry.
        let _ = delete_legacy_keyring_record(id);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        delete_legacy_keyring_record(id)
    }
}

pub fn oauth_status(provider_id: &str) -> Result<Option<OAuthStatus>, String> {
    Ok(read_oauth_record(provider_id)?.map(|rec| rec.to_status()))
}

// ---------------------------------------------------------------------------
// Per-provider refresh serialization lock (prevents racing rotating tokens)
// ---------------------------------------------------------------------------

fn provider_refresh_lock(provider_id: &str) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .entry(provider_id.to_string())
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

// ---------------------------------------------------------------------------
// JWKS & ID Token Cryptographic Verification (RS256)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
struct JwkSet {
    keys: Vec<JwkKey>,
}

#[derive(Debug, Clone, Deserialize)]
struct JwkKey {
    kty: String,
    #[serde(default)]
    kid: Option<String>,
    #[serde(default, rename = "use")]
    key_use: Option<String>,
    #[serde(default)]
    alg: Option<String>,
    #[serde(default)]
    n: Option<String>,
    #[serde(default)]
    e: Option<String>,
}

#[derive(Debug, Clone)]
struct CachedJwks {
    keys: Vec<JwkKey>,
    fetched_at_epoch_secs: u64,
}

static JWKS_CACHE: OnceLock<tokio::sync::Mutex<Option<CachedJwks>>> = OnceLock::new();

fn jwks_cache() -> &'static tokio::sync::Mutex<Option<CachedJwks>> {
    JWKS_CACHE.get_or_init(|| tokio::sync::Mutex::new(None))
}

async fn fetch_jwks_from(uri: &str) -> Result<Vec<JwkKey>, String> {
    let client = build_client(HTTP_TIMEOUT)?;
    let resp = client
        .get(uri)
        .send()
        .await
        .map_err(|_| "OpenAI の公開鍵（JWKS）の取得に失敗しました。".to_string())?;
    if !resp.status().is_success() {
        return Err(format!(
            "OpenAI の公開鍵（JWKS）の取得に失敗しました (HTTP {})。",
            resp.status().as_u16()
        ));
    }
    let set: JwkSet = resp
        .json()
        .await
        .map_err(|_| "OpenAI の公開鍵（JWKS）の解析に失敗しました。".to_string())?;
    Ok(set.keys)
}

async fn get_jwks_keys(force_refresh: bool) -> Result<Vec<JwkKey>, String> {
    let now = now_epoch_secs();
    if !force_refresh {
        let guard = jwks_cache().lock().await;
        if let Some(cached) = guard.as_ref()
            && now.saturating_sub(cached.fetched_at_epoch_secs) < JWKS_CACHE_TTL_SECS
            && !cached.keys.is_empty()
        {
            return Ok(cached.keys.clone());
        }
    }
    let keys = fetch_jwks_from(JWKS_URI).await?;
    let mut guard = jwks_cache().lock().await;
    *guard = Some(CachedJwks {
        keys: keys.clone(),
        fetched_at_epoch_secs: now_epoch_secs(),
    });
    Ok(keys)
}

/// Verifies an RS256 (RSASSA-PKCS1-v1_5 with SHA-256) signature over `signing_input` using raw
/// big-endian RSA public modulus `n` and public exponent `e`.
#[cfg(windows)]
fn verify_rs256_signature(
    signing_input: &[u8],
    signature: &[u8],
    n_bytes: &[u8],
    e_bytes: &[u8],
) -> Result<(), String> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_ALG_HANDLE, BCRYPT_KEY_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
        BCRYPT_PAD_PKCS1, BCRYPT_PKCS1_PADDING_INFO, BCRYPT_RSA_ALGORITHM, BCRYPT_RSAKEY_BLOB,
        BCRYPT_RSAPUBLIC_BLOB, BCRYPT_RSAPUBLIC_MAGIC, BCRYPT_SHA256_ALGORITHM,
        BCryptCloseAlgorithmProvider, BCryptDestroyKey, BCryptImportKeyPair,
        BCryptOpenAlgorithmProvider, BCryptVerifySignature,
    };

    if n_bytes.is_empty() || e_bytes.is_empty() || signature.is_empty() {
        return Err("ID トークンの署名または公開鍵が不正です。".to_string());
    }
    let n_trimmed = trim_leading_zeros(n_bytes);
    let e_trimmed = trim_leading_zeros(e_bytes);
    if n_trimmed.is_empty() || e_trimmed.is_empty() {
        return Err("ID トークンの公開鍵パラメーターが不正です。".to_string());
    }
    let bit_length = (n_trimmed.len() * 8)
        .saturating_sub(n_trimmed[0].leading_zeros() as usize) as u32;
    let header = BCRYPT_RSAKEY_BLOB {
        Magic: BCRYPT_RSAPUBLIC_MAGIC,
        BitLength: bit_length,
        cbPublicExp: e_trimmed.len() as u32,
        cbModulus: n_trimmed.len() as u32,
        cbPrime1: 0,
        cbPrime2: 0,
    };
    let header_bytes = unsafe {
        std::slice::from_raw_parts(
            (&header as *const BCRYPT_RSAKEY_BLOB).cast::<u8>(),
            std::mem::size_of::<BCRYPT_RSAKEY_BLOB>(),
        )
    };
    let mut key_blob =
        Vec::with_capacity(header_bytes.len() + e_trimmed.len() + n_trimmed.len());
    key_blob.extend_from_slice(header_bytes);
    key_blob.extend_from_slice(e_trimmed);
    key_blob.extend_from_slice(n_trimmed);

    let mut alg_handle = BCRYPT_ALG_HANDLE::default();
    let status = unsafe {
        BCryptOpenAlgorithmProvider(
            &mut alg_handle,
            BCRYPT_RSA_ALGORITHM,
            None,
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
        )
    };
    if status.is_err() {
        return Err("RSA 署名検証の初期化に失敗しました。".to_string());
    }

    let mut key_handle = BCRYPT_KEY_HANDLE::default();
    let import_status = unsafe {
        BCryptImportKeyPair(
            alg_handle,
            None,
            BCRYPT_RSAPUBLIC_BLOB,
            &mut key_handle,
            &key_blob,
            0,
        )
    };
    if import_status.is_err() {
        unsafe {
            let _ = BCryptCloseAlgorithmProvider(alg_handle, 0);
        }
        return Err("ID トークン検証用公開鍵のインポートに失敗しました。".to_string());
    }

    let digest = Sha256::digest(signing_input);
    let padding = BCRYPT_PKCS1_PADDING_INFO {
        pszAlgId: BCRYPT_SHA256_ALGORITHM,
    };
    let verify_status = unsafe {
        BCryptVerifySignature(
            key_handle,
            Some((&padding as *const BCRYPT_PKCS1_PADDING_INFO).cast()),
            &digest,
            signature,
            BCRYPT_PAD_PKCS1,
        )
    };

    unsafe {
        let _ = BCryptDestroyKey(key_handle);
        let _ = BCryptCloseAlgorithmProvider(alg_handle, 0);
    }

    if verify_status.is_err() {
        return Err("ID トークンの署名検証に失敗しました。".to_string());
    }
    Ok(())
}

/// Pure-Rust RSASSA-PKCS1-v1_5 (SHA-256) verification for non-Windows targets so the crate compiles
/// and verifies ID token signatures everywhere without requiring extra crates outside Cargo.lock.
#[cfg(not(windows))]
fn verify_rs256_signature(
    signing_input: &[u8],
    signature: &[u8],
    n_bytes: &[u8],
    e_bytes: &[u8],
) -> Result<(), String> {
    let n = trim_leading_zeros(n_bytes);
    let e = trim_leading_zeros(e_bytes);
    if n.is_empty() || e.is_empty() || signature.is_empty() || signature.len() != n.len() {
        return Err("ID トークンの署名検証に失敗しました。".to_string());
    }
    let k = n.len();
    // DigestInfo prefix for SHA-256 per RFC 8017 Section 9.2
    const SHA256_DIGEST_INFO_PREFIX: &[u8] = &[
        0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01,
        0x05, 0x00, 0x04, 0x20,
    ];
    let digest = Sha256::digest(signing_input);
    let t_len = SHA256_DIGEST_INFO_PREFIX.len() + digest.len();
    if k < t_len + 11 {
        return Err("ID トークンの公開鍵サイズが不正です。".to_string());
    }
    let mut expected_em = Vec::with_capacity(k);
    expected_em.push(0x00);
    expected_em.push(0x01);
    expected_em.resize(k - t_len - 1, 0xff);
    expected_em.push(0x00);
    expected_em.extend_from_slice(SHA256_DIGEST_INFO_PREFIX);
    expected_em.extend_from_slice(&digest);

    let actual_em = rsa_modpow_be(signature, e, n)
        .ok_or_else(|| "ID トークンの署名検証に失敗しました。".to_string())?;
    let mut diff = 0u8;
    for (a, b) in actual_em.iter().zip(expected_em.iter()) {
        diff |= a ^ b;
    }
    if actual_em.len() != expected_em.len() || diff != 0 {
        return Err("ID トークンの署名検証に失敗しました。".to_string());
    }
    Ok(())
}

#[cfg(not(windows))]
fn rsa_modpow_be(base: &[u8], exp: &[u8], modulus: &[u8]) -> Option<Vec<u8>> {
    // Reject signature >= modulus per RFC 8017 RSAVP1.
    if cmp_be(base, modulus) != std::cmp::Ordering::Less {
        return None;
    }
    let mod_len = modulus.len();
    let mut result = vec![0u8; mod_len];
    result[mod_len - 1] = 1;
    let mut cur = base.to_vec();
    for &byte in exp.iter().rev() {
        for bit in 0..8 {
            if (byte >> bit) & 1 == 1 {
                result = mul_mod_be(&result, &cur, modulus);
            }
            cur = mul_mod_be(&cur, &cur, modulus);
        }
    }
    Some(result)
}

#[cfg(not(windows))]
fn cmp_be(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    let a = trim_leading_zeros(a);
    let b = trim_leading_zeros(b);
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

#[cfg(not(windows))]
fn mul_mod_be(a: &[u8], b: &[u8], modulus: &[u8]) -> Vec<u8> {
    let mod_len = modulus.len();
    let mut prod = vec![0u8; a.len() + b.len()];
    for (i, &av) in a.iter().enumerate().rev() {
        let mut carry = 0u16;
        for (j, &bv) in b.iter().enumerate().rev() {
            let idx = i + j + 1;
            let sum = u16::from(prod[idx]) + u16::from(av) * u16::from(bv) + carry;
            prod[idx] = (sum & 0xff) as u8;
            carry = sum >> 8;
        }
        prod[i] = prod[i].wrapping_add(carry as u8);
    }
    // Bitwise long division remainder.
    let mut rem = vec![0u8; mod_len + 1];
    for &byte in &prod {
        for bit in (0..8).rev() {
            let mut carry = (byte >> bit) & 1;
            for r in rem.iter_mut().rev() {
                let next = (*r << 1) | carry;
                carry = *r >> 7;
                *r = next;
            }
            if cmp_be(&rem, modulus) != std::cmp::Ordering::Less {
                sub_in_place_be(&mut rem, modulus);
            }
        }
    }
    rem[rem.len() - mod_len..].to_vec()
}

#[cfg(not(windows))]
fn sub_in_place_be(a: &mut [u8], b: &[u8]) {
    let offset = a.len() - b.len();
    let mut borrow = 0i16;
    for i in (0..b.len()).rev() {
        let diff = i16::from(a[offset + i]) - i16::from(b[i]) - borrow;
        if diff < 0 {
            a[offset + i] = (diff + 256) as u8;
            borrow = 1;
        } else {
            a[offset + i] = diff as u8;
            borrow = 0;
        }
    }
    for i in (0..offset).rev() {
        let diff = i16::from(a[i]) - borrow;
        if diff < 0 {
            a[i] = (diff + 256) as u8;
            borrow = 1;
        } else {
            a[i] = diff as u8;
            borrow = 0;
        }
    }
}

fn trim_leading_zeros(bytes: &[u8]) -> &[u8] {
    let first_non_zero = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
    &bytes[first_non_zero..]
}

fn decode_jwt_parts(jwt: &str) -> Result<(Value, Value, String, Vec<u8>), String> {
    let mut parts = jwt.split('.');
    let header_b64 = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ID トークンの形式が不正です。".to_string())?;
    let payload_b64 = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ID トークンのペイロードがありません。".to_string())?;
    let sig_b64 = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ID トークンの署名が欠落しています。".to_string())?;
    if parts.next().is_some() {
        return Err("ID トークンの形式が不正です。".to_string());
    }

    let header_bytes = URL_SAFE_NO_PAD
        .decode(header_b64)
        .map_err(|_| "ID トークンヘッダーのデコードに失敗しました。".to_string())?;
    let header: Value = serde_json::from_slice(&header_bytes)
        .map_err(|_| "ID トークンヘッダーの JSON 解析に失敗しました。".to_string())?;

    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| "ID トークンペイロードのデコードに失敗しました。".to_string())?;
    let claims: Value = serde_json::from_slice(&payload_bytes)
        .map_err(|_| "ID トークンの JSON 解析に失敗しました。".to_string())?;

    let signature = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| "ID トークン署名のデコードに失敗しました。".to_string())?;

    Ok((header, claims, format!("{header_b64}.{payload_b64}"), signature))
}

fn find_matching_jwk<'a>(keys: &'a [JwkKey], kid: Option<&str>) -> Option<&'a JwkKey> {
    let is_rs256_rsa = |k: &&JwkKey| {
        k.kty == "RSA"
            && k.key_use.as_deref().is_none_or(|u| u == "sig")
            && k.alg.as_deref().is_none_or(|a| a == "RS256")
            && k.n.is_some()
            && k.e.is_some()
    };
    if let Some(kid) = kid {
        keys.iter()
            .filter(is_rs256_rsa)
            .find(|k| k.kid.as_deref() == Some(kid))
    } else {
        let candidates: Vec<&JwkKey> = keys.iter().filter(is_rs256_rsa).collect();
        if candidates.len() == 1 {
            Some(candidates[0])
        } else {
            None
        }
    }
}

/// Verifies an ID token's cryptographic RS256 signature against `keys` AND validates all required
/// OIDC claims (`iss`, `aud`, `azp` if multi-aud, `exp`, `nbf`, `nonce`, `sub`).
fn verify_id_token_with_keys(
    id_token: &str,
    expected_client_id: &str,
    expected_nonce: &str,
    keys: &[JwkKey],
    now: u64,
) -> Result<(String, Option<String>), String> {
    let (header, claims, signing_input, signature) = decode_jwt_parts(id_token)?;

    let alg = header
        .get("alg")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if alg != "RS256" {
        return Err("ID トークンの署名アルゴリズムがサポート対象外です。".to_string());
    }
    let kid = header.get("kid").and_then(Value::as_str);
    let key = find_matching_jwk(keys, kid)
        .ok_or_else(|| "ID トークンに対応する署名検証鍵が見つかりません。".to_string())?;
    let n_bytes = URL_SAFE_NO_PAD
        .decode(key.n.as_deref().unwrap_or_default())
        .map_err(|_| "公開鍵 (n) のデコードに失敗しました。".to_string())?;
    let e_bytes = URL_SAFE_NO_PAD
        .decode(key.e.as_deref().unwrap_or_default())
        .map_err(|_| "公開鍵 (e) のデコードに失敗しました。".to_string())?;

    verify_rs256_signature(signing_input.as_bytes(), &signature, &n_bytes, &e_bytes)?;

    let iss = claims
        .get("iss")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if iss != ISSUER {
        return Err("ID トークンの発行者が一致しません。".to_string());
    }
    let aud_ok = match claims.get("aud") {
        Some(Value::String(s)) => s == expected_client_id,
        Some(Value::Array(arr)) => {
            let contains = arr
                .iter()
                .any(|item| item.as_str() == Some(expected_client_id));
            let azp_ok = if arr.len() > 1 {
                claims.get("azp").and_then(Value::as_str) == Some(expected_client_id)
            } else {
                true
            };
            contains && azp_ok
        }
        _ => false,
    };
    if !aud_ok {
        return Err("ID トークンの audience がクライアントIDと一致しません。".to_string());
    }
    let nonce = claims
        .get("nonce")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if nonce != expected_nonce {
        return Err("ID トークンの nonce が一致しません。".to_string());
    }
    let exp = claims
        .get("exp")
        .and_then(Value::as_u64)
        .ok_or_else(|| "ID トークンに有効期限 (exp) が含まれていません。".to_string())?;
    if exp.saturating_add(CLOCK_SKEW_SECS) < now {
        return Err("ID トークンの有効期限が切れています。".to_string());
    }
    if let Some(nbf) = claims.get("nbf").and_then(Value::as_u64)
        && nbf > now.saturating_add(CLOCK_SKEW_SECS)
    {
        return Err("ID トークンの有効開始時刻 (nbf) が未来です。".to_string());
    }
    let sub = claims
        .get("sub")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ID トークンに subject が含まれていません。".to_string())?
        .to_owned();
    let email = claims
        .get("email")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    Ok((sub, email))
}

async fn verify_id_token_online(
    id_token: &str,
    expected_client_id: &str,
    expected_nonce: &str,
) -> Result<(String, Option<String>), String> {
    let (header, _, _, _) = decode_jwt_parts(id_token)?;
    let kid = header.get("kid").and_then(Value::as_str);

    let keys = get_jwks_keys(false).await?;
    let keys = if find_matching_jwk(&keys, kid).is_none() {
        // Key rotation fallback: refresh JWKS once if the kid is not in cache.
        get_jwks_keys(true).await?
    } else {
        keys
    };
    verify_id_token_with_keys(
        id_token,
        expected_client_id,
        expected_nonce,
        &keys,
        now_epoch_secs(),
    )
}

// ---------------------------------------------------------------------------
// OAuth URL / Callback / Token Exchange / Refresh / Sign-Out
// ---------------------------------------------------------------------------

fn random_url_token() -> String {
    let mut bytes = [0u8; 32];
    let a = *Uuid::new_v4().as_bytes();
    let b = *Uuid::new_v4().as_bytes();
    bytes[..16].copy_from_slice(&a);
    bytes[16..].copy_from_slice(&b);
    URL_SAFE_NO_PAD.encode(bytes)
}

fn pkce_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

fn encode_query(params: &[(&str, &str)]) -> String {
    params
        .iter()
        .map(|(k, v)| {
            format!(
                "{}={}",
                utf8_percent_encode(k, QUERY_ENCODE_SET),
                utf8_percent_encode(v, QUERY_ENCODE_SET)
            )
        })
        .collect::<Vec<_>>()
        .join("&")
}

fn build_authorize_url(
    existing: Option<&OAuthCredentialRecord>,
    host_id: &str,
    redirect_uri: &str,
    state: &str,
    nonce: &str,
    challenge: &str,
    request_reconsent: bool,
) -> String {
    let mut params: Vec<(&str, &str)> = Vec::with_capacity(13);
    if let Some(record) = existing.filter(|r| !r.client_id.trim().is_empty()) {
        params.push(("client_id", &record.client_id));
        if let Some(id_token) = record.id_token.as_deref().filter(|s| !s.is_empty()) {
            params.push(("id_token_hint", id_token));
        }
        if let Some(email) = record.email.as_deref().filter(|s| !s.is_empty()) {
            params.push(("login_hint", email));
        }
        if request_reconsent {
            params.push(("prompt", "consent"));
        }
    } else {
        params.push(("client_id", DYNAMIC_CLIENT_ID));
        params.push(("agent_name_hint", AGENT_NAME_HINT));
    }
    params.push(("ext_agent_host_id", host_id));
    params.push(("response_type", "code"));
    params.push(("redirect_uri", redirect_uri));
    params.push(("scope", SCOPES));
    params.push(("resource", RESOURCE_URI));
    params.push(("state", state));
    params.push(("nonce", nonce));
    params.push(("code_challenge_method", "S256"));
    params.push(("code_challenge", challenge));
    format!("{AUTHORIZE_ENDPOINT}?{}", encode_query(&params))
}

fn parse_query_map(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = percent_decode_str(&k.replace('+', " "))
            .decode_utf8_lossy()
            .into_owned();
        let val = percent_decode_str(&v.replace('+', " "))
            .decode_utf8_lossy()
            .into_owned();
        map.insert(key, val);
    }
    map
}

/// Extracts only non-sensitive OAuth error code/description from token endpoint error bodies so
/// raw token payloads or opaque secrets are never surfaced into error messages or logs.
fn sanitized_oauth_error_detail(body_text: &str) -> (String, Option<String>) {
    let Ok(v) = serde_json::from_str::<Value>(body_text) else {
        return (String::new(), None);
    };
    let code = v
        .get("error")
        .and_then(Value::as_str)
        .or_else(|| v.pointer("/error/code").and_then(Value::as_str))
        .unwrap_or_default()
        .to_string();
    let desc = v
        .get("error_description")
        .and_then(Value::as_str)
        .or_else(|| v.pointer("/error/message").and_then(Value::as_str))
        .map(|s| s.trim().chars().take(180).collect::<String>())
        .filter(|s| !s.is_empty());
    (code, desc)
}

async fn wait_for_callback(
    listener: TcpListener,
    expected_state: &str,
) -> Result<HashMap<String, String>, String> {
    let deadline = tokio::time::Instant::now() + AUTH_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("サインインがタイムアウトしました。もう一度お試しください。".to_string());
        }
        let (mut stream, _) = tokio::time::timeout(remaining, listener.accept())
            .await
            .map_err(|_| "サインインがタイムアウトしました。もう一度お試しください。".to_string())?
            .map_err(|e| format!("ローカルコールバックの待機に失敗しました: {e}"))?;

        let mut buf = vec![0u8; 8192];
        let n = stream.read(&mut buf).await.unwrap_or(0);
        if n == 0 {
            continue;
        }
        let request = String::from_utf8_lossy(&buf[..n]);
        let first_line = request.lines().next().unwrap_or("");
        let target = first_line.split_whitespace().nth(1).unwrap_or("");
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if path != CALLBACK_PATH {
            let response = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(response.as_bytes()).await;
            continue;
        }

        let params = parse_query_map(query);
        let ok = !params.contains_key("error")
            && params.get("state").map(String::as_str) == Some(expected_state);
        let html = if ok {
            "<!doctype html><meta charset=\"utf-8\"><title>Mumo</title><body style=\"font-family:system-ui,sans-serif;display:grid;place-items:center;height:100vh;margin:0;background:#111;color:#eee\"><div style=\"text-align:center\"><h2>サインインが完了しました</h2><p>このタブを閉じて Mumo に戻ってください。</p></div></body>"
        } else {
            "<!doctype html><meta charset=\"utf-8\"><title>Mumo</title><body style=\"font-family:system-ui,sans-serif;display:grid;place-items:center;height:100vh;margin:0;background:#111;color:#eee\"><div style=\"text-align:center\"><h2>サインインを完了できませんでした</h2><p>このタブを閉じて Mumo でやり直してください。</p></div></body>"
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
        return Ok(params);
    }
}

/// Validates granted scopes strictly from the token endpoint response (never trusting query
/// callback scopes alone for authorization decisions).
fn parse_and_validate_usage_scopes(token_json: &Value) -> Result<Vec<String>, String> {
    let scope_raw = token_json
        .get("scope")
        .and_then(Value::as_str)
        .unwrap_or("");
    let scopes: Vec<String> = scope_raw
        .split_whitespace()
        .map(ToString::to_string)
        .collect();
    if !scopes.iter().any(|s| s == REQUIRED_USAGE_SCOPE) {
        return Err(
            "ChatGPT プラン利用の権限（chatgpt.tokens.use.direct）が付与されませんでした。"
                .to_string(),
        );
    }
    Ok(scopes)
}

/// Runs the interactive Sign in with ChatGPT OAuth 2.0 + PKCE flow in the system browser.
pub async fn start_chatgpt_oauth(provider_id: &str) -> Result<OAuthStatus, String> {
    let provider_id = validate_provider_id(provider_id)?;
    let existing = read_oauth_record(provider_id)?;
    let host_id = existing
        .as_ref()
        .map(|r| r.ext_agent_host_id.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or(load_or_create_host_id()?);

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("ローカルコールバックポートを開けませんでした: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("ローカルポート取得に失敗しました: {e}"))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}{CALLBACK_PATH}");

    let state = random_url_token();
    let nonce = random_url_token();
    let verifier = random_url_token();
    let challenge = pkce_challenge(&verifier);

    let needs_reconsent = existing
        .as_ref()
        .is_some_and(|rec| !rec.client_id.trim().is_empty() && !rec.has_usage_scope());

    let auth_url = build_authorize_url(
        existing.as_ref(),
        &host_id,
        &redirect_uri,
        &state,
        &nonce,
        &challenge,
        needs_reconsent,
    );

    open::that_detached(&auth_url)
        .map_err(|_| "サインイン用ブラウザーを開けませんでした。".to_string())?;

    let params = wait_for_callback(listener, &state).await?;

    if params.get("state").map(String::as_str) != Some(state.as_str()) {
        return Err("OAuth state の検証に失敗しました。".to_string());
    }
    if let Some(error) = params.get("error") {
        let desc = params
            .get("error_description")
            .map(String::as_str)
            .unwrap_or("");
        if error == "access_denied" {
            return Err("サインインがキャンセルされました。".to_string());
        }
        return Err(if desc.is_empty() {
            format!("サインインエラー: {error}")
        } else {
            format!("サインインエラー ({error}): {desc}")
        });
    }

    let code = params
        .get("code")
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "認可コードが返されませんでした。".to_string())?;

    let issued_client_id = if let Some(existing_rec) = existing
        .as_ref()
        .filter(|r| !r.client_id.trim().is_empty())
    {
        if let Some(cb_client) = params.get("client_id").filter(|s| !s.trim().is_empty())
            && cb_client != &existing_rec.client_id
        {
            return Err("コールバックのクライアントIDが既存の登録と一致しません。".to_string());
        }
        existing_rec.client_id.clone()
    } else {
        params
            .get("client_id")
            .filter(|s| !s.trim().is_empty() && s.as_str() != DYNAMIC_CLIENT_ID)
            .cloned()
            .ok_or_else(|| "クライアントIDの発行が完了しませんでした。".to_string())?
    };

    let client = build_client(HTTP_TIMEOUT)?;
    let form = encode_query(&[
        ("grant_type", "authorization_code"),
        ("client_id", &issued_client_id),
        ("code", code),
        ("code_verifier", &verifier),
        ("redirect_uri", &redirect_uri),
        ("resource", RESOURCE_URI),
    ]);
    let resp = client
        .post(TOKEN_ENDPOINT)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(form)
        .send()
        .await
        .map_err(|_| "トークン交換に失敗しました。ネットワーク接続を確認してください。".to_string())?;

    let status = resp.status();
    let body_text = resp
        .text()
        .await
        .map_err(|_| "トークン応答の読み込みに失敗しました。".to_string())?;
    if !status.is_success() {
        let (code, desc) = sanitized_oauth_error_detail(&body_text);
        return Err(match (code.is_empty(), desc) {
            (false, Some(d)) => {
                format!("トークン交換に失敗しました (HTTP {} / {code}): {d}", status.as_u16())
            }
            (false, None) => format!("トークン交換に失敗しました (HTTP {} / {code})。", status.as_u16()),
            (true, Some(d)) => format!("トークン交換に失敗しました (HTTP {}): {d}", status.as_u16()),
            (true, None) => format!("トークン交換に失敗しました (HTTP {})。", status.as_u16()),
        });
    }

    let token_json: Value = serde_json::from_str(&body_text)
        .map_err(|_| "トークン応答の JSON 解析に失敗しました。".to_string())?;
    let access_token = token_json
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "アクセストークンが返されませんでした。".to_string())?
        .to_owned();
    let refresh_token = token_json
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| existing.as_ref().and_then(|r| r.refresh_token.clone()));
    let id_token = token_json
        .get("id_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .ok_or_else(|| "ID トークンが返されませんでした。".to_string())?;
    let expires_in = token_json
        .get("expires_in")
        .and_then(Value::as_u64)
        .unwrap_or(3600);

    // 1. Cryptographically verify the ID token signature & OIDC claims BEFORE storing anything.
    let (subject, email) = verify_id_token_online(&id_token, &issued_client_id, &nonce).await?;

    if let Some(prev) = existing.as_ref().filter(|r| !r.subject.is_empty())
        && prev.subject != subject
    {
        return Err(
            "別の ChatGPT アカウントでサインインされました。新しいプロバイダーとして追加してください。"
                .to_string(),
        );
    }

    // 2. Verify granted scopes from the token response strictly include `chatgpt.tokens.use.direct`.
    let scopes = parse_and_validate_usage_scopes(&token_json)?;

    let record = OAuthCredentialRecord {
        issuer: ISSUER.to_string(),
        subject,
        email,
        client_id: issued_client_id,
        ext_agent_host_id: host_id,
        id_token: Some(id_token),
        access_token: Some(access_token),
        refresh_token,
        expires_at_epoch_secs: now_epoch_secs().saturating_add(expires_in),
        scopes,
    };
    store_oauth_record(provider_id, &record)?;
    Ok(record.to_status())
}

/// Returns a valid OAuth access token for `provider_id`, refreshing when near expiry.
/// Refreshes are serialized per provider so rotating refresh tokens cannot race.
pub async fn resolve_oauth_access_token(provider_id: &str) -> Result<String, String> {
    let provider_id = validate_provider_id(provider_id)?;
    let lock = provider_refresh_lock(provider_id);
    let _guard = lock.lock().await;

    let mut record = read_oauth_record(provider_id)?.ok_or_else(|| {
        tag_error(
            ERROR_PREFIX_OAUTH_REAUTH,
            "ChatGPT アカウントでサインインしてください。",
        )
    })?;

    if !record.has_usage_scope() {
        return Err(tag_error(
            ERROR_PREFIX_OAUTH_REAUTH,
            "ChatGPT プラン利用の権限が付与されていません。設定から再サインインしてください。",
        ));
    }

    if let Some(token) = record.access_token.as_deref().filter(|s| !s.is_empty())
        && now_epoch_secs().saturating_add(REFRESH_LEEWAY_SECS) < record.expires_at_epoch_secs
    {
        return Ok(token.to_owned());
    }

    let refresh_token = record
        .refresh_token
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            tag_error(
                ERROR_PREFIX_OAUTH_REAUTH,
                "セッションの有効期限が切れました。ChatGPT に再サインインしてください。",
            )
        })?
        .to_owned();

    let client = build_client(HTTP_TIMEOUT)?;
    let form = encode_query(&[
        ("grant_type", "refresh_token"),
        ("client_id", &record.client_id),
        ("refresh_token", &refresh_token),
        ("resource", RESOURCE_URI),
    ]);
    let resp = client
        .post(TOKEN_ENDPOINT)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(form)
        .send()
        .await
        .map_err(|_| {
            "トークンの更新に失敗しました。ネットワーク接続を確認してください。".to_string()
        })?;

    let status = resp.status();
    let body_text = resp
        .text()
        .await
        .map_err(|_| "トークン更新応答の読み込みに失敗しました。".to_string())?;

    if !status.is_success() {
        let (err_code, desc) = sanitized_oauth_error_detail(&body_text);
        if matches!(
            err_code.as_str(),
            "invalid_grant"
                | "invalid_refresh_token"
                | "token_expired"
                | "refresh_token_expired"
                | "refresh_token_invalidated"
                | "refresh_token_reused"
        ) {
            record.access_token = None;
            record.refresh_token = None;
            record.expires_at_epoch_secs = 0;
            let _ = store_oauth_record(provider_id, &record);
            return Err(tag_error(
                ERROR_PREFIX_OAUTH_REAUTH,
                "ChatGPT の認証が失効しました。設定から再サインインしてください。",
            ));
        }
        return Err(match (err_code.is_empty(), desc) {
            (false, Some(d)) => {
                format!("トークンの更新に失敗しました (HTTP {} / {err_code}): {d}", status.as_u16())
            }
            (false, None) => {
                format!("トークンの更新に失敗しました (HTTP {} / {err_code})。", status.as_u16())
            }
            (true, Some(d)) => format!("トークンの更新に失敗しました (HTTP {}): {d}", status.as_u16()),
            (true, None) => format!("トークンの更新に失敗しました (HTTP {})。", status.as_u16()),
        });
    }

    let token_json: Value = serde_json::from_str(&body_text)
        .map_err(|_| "トークン更新応答の JSON 解析に失敗しました。".to_string())?;
    let new_access = token_json
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "更新後のアクセストークンが返されませんでした。".to_string())?
        .to_owned();
    let new_refresh = token_json
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or(Some(refresh_token));
    let expires_in = token_json
        .get("expires_in")
        .and_then(Value::as_u64)
        .unwrap_or(3600);
    if let Some(scope_raw) = token_json.get("scope").and_then(Value::as_str) {
        record.scopes = scope_raw
            .split_whitespace()
            .map(ToString::to_string)
            .collect();
    }
    record.access_token = Some(new_access.clone());
    record.refresh_token = new_refresh;
    record.expires_at_epoch_secs = now_epoch_secs().saturating_add(expires_in);
    store_oauth_record(provider_id, &record)?;
    if !record.has_usage_scope() {
        return Err(tag_error(
            ERROR_PREFIX_OAUTH_REAUTH,
            "ChatGPT プラン利用の権限が失効しました。設定から再サインインしてください。",
        ));
    }
    Ok(new_access)
}

/// Revokes the renewable session when possible and clears local tokens while keeping the
/// account/client mapping (`client_id`, `ext_agent_host_id`, `subject`, `email`) for future
/// returning sign-in per OpenAI SIWC guidelines.
pub async fn sign_out_chatgpt_oauth(provider_id: &str) -> Result<(), String> {
    let provider_id = validate_provider_id(provider_id)?;
    let Some(mut record) = read_oauth_record(provider_id)? else {
        return Ok(());
    };
    if let Some(refresh_token) = record.refresh_token.as_deref().filter(|s| !s.is_empty())
        && let Ok(client) = build_client(HTTP_TIMEOUT)
    {
        let form = encode_query(&[
            ("token", refresh_token),
            ("token_type_hint", "refresh_token"),
            ("client_id", &record.client_id),
        ]);
        let _ = client
            .post(REVOCATION_ENDPOINT)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(form)
            .send()
            .await;
    }
    record.access_token = None;
    record.refresh_token = None;
    record.id_token = None;
    record.expires_at_epoch_secs = 0;
    store_oauth_record(provider_id, &record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pkce_challenge_matches_rfc7636_vector() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            pkce_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn authorize_url_uses_dynamic_client_on_first_registration() {
        let url = build_authorize_url(
            None,
            "urn:uuid:11111111-1111-1111-1111-111111111111",
            "http://127.0.0.1:1455/auth/callback",
            "state-1",
            "nonce-1",
            "challenge-1",
            false,
        );
        assert!(url.starts_with("https://auth.openai.com/api/accounts/authorize?"));
        assert!(url.contains("client_id=dynamic_agent_client"));
        assert!(url.contains("agent_name_hint=Mumo"));
        assert!(url.contains("chatgpt.tokens.use.direct"));
        assert!(!url.contains("prompt=consent"));
    }

    #[test]
    fn authorize_url_reuses_issued_client_and_omits_agent_name_hint() {
        let existing = OAuthCredentialRecord {
            issuer: ISSUER.into(),
            subject: "sub-123".into(),
            email: Some("user@example.com".into()),
            client_id: "oaiapp_saved".into(),
            ext_agent_host_id: "urn:uuid:22222222-2222-2222-2222-222222222222".into(),
            id_token: Some("id-tok-hint".into()),
            access_token: None,
            refresh_token: None,
            expires_at_epoch_secs: 0,
            scopes: vec!["openid".into()],
        };
        let url = build_authorize_url(
            Some(&existing),
            &existing.ext_agent_host_id,
            "http://127.0.0.1:54321/auth/callback",
            "state-2",
            "nonce-2",
            "challenge-2",
            true,
        );
        assert!(url.contains("client_id=oaiapp_saved"));
        assert!(!url.contains("agent_name_hint="));
        assert!(url.contains("id_token_hint=id-tok-hint"));
        assert!(url.contains("login_hint=user%40example.com"));
        assert!(url.contains("prompt=consent"));
    }

    #[test]
    fn query_parser_decodes_callback_params() {
        let map = parse_query_map(
            "code=abc123&scope=openid+profile+chatgpt.tokens.use.direct&state=s1&client_id=oaiapp_1",
        );
        assert_eq!(map.get("code").map(String::as_str), Some("abc123"));
        assert_eq!(map.get("client_id").map(String::as_str), Some("oaiapp_1"));
        assert_eq!(
            map.get("scope").map(String::as_str),
            Some("openid profile chatgpt.tokens.use.direct")
        );
    }

    #[test]
    fn debug_impl_redacts_tokens() {
        let record = OAuthCredentialRecord {
            issuer: ISSUER.into(),
            subject: "sub-1".into(),
            email: Some("user@example.com".into()),
            client_id: "oaiapp_1".into(),
            ext_agent_host_id: "urn:uuid:11111111-1111-1111-1111-111111111111".into(),
            id_token: Some("secret-id-token-value".into()),
            access_token: Some("secret-access-token-value".into()),
            refresh_token: Some("secret-refresh-token-value".into()),
            expires_at_epoch_secs: 1_900_000_000,
            scopes: vec![REQUIRED_USAGE_SCOPE.into()],
        };
        let formatted = format!("{record:?}");
        assert!(!formatted.contains("secret-id-token-value"));
        assert!(!formatted.contains("secret-access-token-value"));
        assert!(!formatted.contains("secret-refresh-token-value"));
        assert!(formatted.contains("has_access_token: true"));
    }

    #[test]
    fn scope_validation_requires_chatgpt_usage_scope_from_token_response() {
        let ok = json!({
            "scope": "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct"
        });
        assert!(parse_and_validate_usage_scopes(&ok).is_ok());

        let missing = json!({
            "scope": "openid profile email"
        });
        assert!(parse_and_validate_usage_scopes(&missing).is_err());

        let absent = json!({});
        assert!(parse_and_validate_usage_scopes(&absent).is_err());
    }

    #[test]
    fn status_reports_connected_reauth_and_plan_usage_disabled() {
        let mut rec = OAuthCredentialRecord {
            issuer: ISSUER.into(),
            subject: "sub-1".into(),
            email: Some("a@example.com".into()),
            client_id: "oaiapp_1".into(),
            ext_agent_host_id: "urn:uuid:11111111-1111-1111-1111-111111111111".into(),
            id_token: Some("id".into()),
            access_token: Some("access".into()),
            refresh_token: Some("refresh".into()),
            expires_at_epoch_secs: 9999999999,
            scopes: vec!["openid".into(), REQUIRED_USAGE_SCOPE.into()],
        };
        assert_eq!(rec.to_status().state(), OAuthConnectionState::Connected);
        assert!(!rec.to_status().needs_reauth);

        // Missing usage scope -> never treated as connected.
        rec.scopes = vec!["openid".into()];
        assert!(!rec.to_status().connected);
        assert_eq!(
            rec.to_status().state(),
            OAuthConnectionState::PlanUsageDisabled
        );

        // Revoked / signed-out tokens with retained client_id -> NeedsReauth.
        rec.scopes = vec![REQUIRED_USAGE_SCOPE.into()];
        rec.access_token = None;
        rec.refresh_token = None;
        assert!(!rec.to_status().connected);
        assert!(rec.to_status().needs_reauth);
        assert_eq!(rec.to_status().state(), OAuthConnectionState::NeedsReauth);

        // Expired access token with no refresh token -> NeedsReauth (not connected).
        rec.access_token = Some("expired-access".into());
        rec.refresh_token = None;
        rec.expires_at_epoch_secs = 1_000;
        let expired_status = rec.to_status_at(2_000);
        assert!(!expired_status.connected);
        assert!(expired_status.needs_reauth);
        assert_eq!(expired_status.state(), OAuthConnectionState::NeedsReauth);

        // Expired access token WITH refresh token -> still connected (auto-refreshable).
        rec.refresh_token = Some("valid-refresh".into());
        let refreshable_status = rec.to_status_at(2_000);
        assert!(refreshable_status.connected);
        assert!(!refreshable_status.needs_reauth);
        assert_eq!(refreshable_status.state(), OAuthConnectionState::Connected);
    }

    #[cfg(windows)]
    mod win_crypto_tests {
        use super::*;
        use windows::Win32::Security::Cryptography::{
            BCRYPT_ALG_HANDLE, BCRYPT_KEY_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
            BCRYPT_PAD_PKCS1, BCRYPT_PKCS1_PADDING_INFO, BCRYPT_RSA_ALGORITHM, BCRYPT_RSAKEY_BLOB,
            BCRYPT_RSAPUBLIC_BLOB, BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider,
            BCryptDestroyKey, BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenerateKeyPair,
            BCryptOpenAlgorithmProvider, BCryptSignHash,
        };

        struct TestRsaKeypair {
            alg: BCRYPT_ALG_HANDLE,
            key: BCRYPT_KEY_HANDLE,
            jwk: JwkKey,
        }

        impl TestRsaKeypair {
            fn generate(kid: &str) -> Self {
                let mut alg = BCRYPT_ALG_HANDLE::default();
                let st = unsafe {
                    BCryptOpenAlgorithmProvider(
                        &mut alg,
                        BCRYPT_RSA_ALGORITHM,
                        None,
                        BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
                    )
                };
                assert!(st.is_ok());

                let mut key = BCRYPT_KEY_HANDLE::default();
                assert!(unsafe { BCryptGenerateKeyPair(alg, &mut key, 2048, 0) }.is_ok());
                assert!(unsafe { BCryptFinalizeKeyPair(key, 0) }.is_ok());

                let mut blob_len = 0u32;
                assert!(
                    unsafe {
                        BCryptExportKey(key, None, BCRYPT_RSAPUBLIC_BLOB, None, &mut blob_len, 0)
                    }
                    .is_ok()
                );
                let mut blob = vec![0u8; blob_len as usize];
                assert!(
                    unsafe {
                        BCryptExportKey(
                            key,
                            None,
                            BCRYPT_RSAPUBLIC_BLOB,
                            Some(&mut blob),
                            &mut blob_len,
                            0,
                        )
                    }
                    .is_ok()
                );
                let header = unsafe { *(blob.as_ptr().cast::<BCRYPT_RSAKEY_BLOB>()) };
                let header_size = std::mem::size_of::<BCRYPT_RSAKEY_BLOB>();
                let e_end = header_size + header.cbPublicExp as usize;
                let n_end = e_end + header.cbModulus as usize;
                let e_bytes = &blob[header_size..e_end];
                let n_bytes = &blob[e_end..n_end];

                Self {
                    alg,
                    key,
                    jwk: JwkKey {
                        kty: "RSA".into(),
                        kid: Some(kid.into()),
                        key_use: Some("sig".into()),
                        alg: Some("RS256".into()),
                        n: Some(URL_SAFE_NO_PAD.encode(n_bytes)),
                        e: Some(URL_SAFE_NO_PAD.encode(e_bytes)),
                    },
                }
            }

            fn sign_jwt(&self, header: &Value, payload: &Value) -> String {
                let h = URL_SAFE_NO_PAD.encode(serde_json::to_vec(header).unwrap());
                let p = URL_SAFE_NO_PAD.encode(serde_json::to_vec(payload).unwrap());
                let signing_input = format!("{h}.{p}");
                let digest = Sha256::digest(signing_input.as_bytes());
                let padding = BCRYPT_PKCS1_PADDING_INFO {
                    pszAlgId: BCRYPT_SHA256_ALGORITHM,
                };
                let mut sig_len = 0u32;
                assert!(
                    unsafe {
                        BCryptSignHash(
                            self.key,
                            Some((&padding as *const BCRYPT_PKCS1_PADDING_INFO).cast()),
                            &digest,
                            None,
                            &mut sig_len,
                            BCRYPT_PAD_PKCS1,
                        )
                    }
                    .is_ok()
                );
                let mut sig = vec![0u8; sig_len as usize];
                assert!(
                    unsafe {
                        BCryptSignHash(
                            self.key,
                            Some((&padding as *const BCRYPT_PKCS1_PADDING_INFO).cast()),
                            &digest,
                            Some(&mut sig),
                            &mut sig_len,
                            BCRYPT_PAD_PKCS1,
                        )
                    }
                    .is_ok()
                );
                let s = URL_SAFE_NO_PAD.encode(&sig);
                format!("{signing_input}.{s}")
            }
        }

        impl Drop for TestRsaKeypair {
            fn drop(&mut self) {
                unsafe {
                    let _ = BCryptDestroyKey(self.key);
                    let _ = BCryptCloseAlgorithmProvider(self.alg, 0);
                }
            }
        }

        #[test]
        fn id_token_verification_accepts_valid_and_rejects_invalid_signature_and_claims() {
            let kp = TestRsaKeypair::generate("kid-1");
            let other_kp = TestRsaKeypair::generate("kid-1");
            let now = 1_800_000_000u64;
            let header = json!({ "alg": "RS256", "kid": "kid-1", "typ": "JWT" });
            let valid_payload = json!({
                "iss": ISSUER,
                "aud": "oaiapp_client1",
                "nonce": "nonce-xyz",
                "exp": now + 3600,
                "sub": "user-sub-1",
                "email": "user@example.com"
            });
            let valid_jwt = kp.sign_jwt(&header, &valid_payload);
            let keys = vec![kp.jwk.clone()];

            // 1. Valid signature + valid claims succeed.
            let (sub, email) = verify_id_token_with_keys(
                &valid_jwt,
                "oaiapp_client1",
                "nonce-xyz",
                &keys,
                now,
            )
            .unwrap();
            assert_eq!(sub, "user-sub-1");
            assert_eq!(email.as_deref(), Some("user@example.com"));

            // 2. Tampered signature rejected.
            let tampered = format!("{valid_jwt}A");
            assert!(
                verify_id_token_with_keys(&tampered, "oaiapp_client1", "nonce-xyz", &keys, now)
                    .is_err()
            );

            // 3. Signed by different key rejected.
            let wrong_key_jwt = other_kp.sign_jwt(&header, &valid_payload);
            assert!(
                verify_id_token_with_keys(
                    &wrong_key_jwt,
                    "oaiapp_client1",
                    "nonce-xyz",
                    &keys,
                    now
                )
                .is_err()
            );

            // 4. alg=none rejected.
            let alg_none = kp.sign_jwt(&json!({ "alg": "none", "kid": "kid-1" }), &valid_payload);
            assert!(
                verify_id_token_with_keys(&alg_none, "oaiapp_client1", "nonce-xyz", &keys, now)
                    .is_err()
            );

            // 5. Wrong issuer rejected.
            let mut bad_iss = valid_payload.clone();
            bad_iss["iss"] = json!("https://evil.example.com");
            let bad_iss_jwt = kp.sign_jwt(&header, &bad_iss);
            assert!(
                verify_id_token_with_keys(&bad_iss_jwt, "oaiapp_client1", "nonce-xyz", &keys, now)
                    .is_err()
            );

            // 6. Wrong audience rejected.
            assert!(
                verify_id_token_with_keys(&valid_jwt, "oaiapp_other", "nonce-xyz", &keys, now)
                    .is_err()
            );

            // 7. Wrong nonce rejected.
            assert!(
                verify_id_token_with_keys(&valid_jwt, "oaiapp_client1", "wrong-nonce", &keys, now)
                    .is_err()
            );

            // 8. Expired beyond clock skew rejected (missing exp also rejected).
            let mut expired = valid_payload.clone();
            expired["exp"] = json!(now - CLOCK_SKEW_SECS - 10);
            let expired_jwt = kp.sign_jwt(&header, &expired);
            assert!(
                verify_id_token_with_keys(&expired_jwt, "oaiapp_client1", "nonce-xyz", &keys, now)
                    .is_err()
            );
            let mut missing_exp = valid_payload.clone();
            missing_exp.as_object_mut().unwrap().remove("exp");
            let missing_exp_jwt = kp.sign_jwt(&header, &missing_exp);
            assert!(
                verify_id_token_with_keys(
                    &missing_exp_jwt,
                    "oaiapp_client1",
                    "nonce-xyz",
                    &keys,
                    now
                )
                .is_err()
            );
        }

        #[test]
        fn dpapi_handles_oversized_credentials_reload_refresh_signout_and_safe_migration() {
            let temp = tempfile::tempdir().unwrap();
            let dir = temp.path().join("oauth");

            // Build an OAuth record well over Windows Credential Manager's 2,560-byte limit (>6 KB).
            let oversized = OAuthCredentialRecord {
                issuer: ISSUER.into(),
                subject: "sub-oversized-user".into(),
                email: Some("user@example.com".into()),
                client_id: "oaiapp_oversized".into(),
                ext_agent_host_id: "urn:uuid:33333333-3333-3333-3333-333333333333".into(),
                id_token: Some("I".repeat(2200)),
                access_token: Some("A".repeat(2400)),
                refresh_token: Some("R".repeat(1800)),
                expires_at_epoch_secs: 1_900_000_000,
                scopes: vec![
                    "openid".into(),
                    "profile".into(),
                    "email".into(),
                    "offline_access".into(),
                    "resource.invoke".into(),
                    REQUIRED_USAGE_SCOPE.into(),
                ],
            };
            let serialized_len = serde_json::to_string(&oversized).unwrap().len();
            assert!(
                serialized_len > 6000,
                "test record must exceed 2,560-byte CREDENTIALW limit (was {serialized_len})"
            );

            // 1. Save & reload round-trip.
            store_dpapi_record_in_dir(&dir, "chatgpt-main", &oversized).unwrap();
            let reloaded = read_dpapi_record_from_dir(&dir, "chatgpt-main")
                .unwrap()
                .unwrap();
            assert_eq!(reloaded.client_id, oversized.client_id);
            assert_eq!(reloaded.ext_agent_host_id, oversized.ext_agent_host_id);
            assert_eq!(reloaded.access_token, oversized.access_token);
            assert_eq!(reloaded.refresh_token, oversized.refresh_token);
            assert_eq!(reloaded.id_token, oversized.id_token);

            // Raw file on disk must be encrypted (never contain plaintext tokens).
            let on_disk =
                std::fs::read(dpapi_record_path(&dir, "chatgpt-main").unwrap()).unwrap();
            assert!(!on_disk.windows(16).any(|w| w == b"AAAAAAAAAAAAAAAA"));

            // 2. Refresh updates tokens atomically while preserving host_id & client_id.
            let mut refreshed = reloaded.clone();
            refreshed.access_token = Some("B".repeat(2600));
            refreshed.refresh_token = Some("S".repeat(1900));
            refreshed.expires_at_epoch_secs = 1_900_003_600;
            store_dpapi_record_in_dir(&dir, "chatgpt-main", &refreshed).unwrap();
            let after_refresh = read_dpapi_record_from_dir(&dir, "chatgpt-main")
                .unwrap()
                .unwrap();
            assert_eq!(after_refresh.access_token, refreshed.access_token);
            assert_eq!(after_refresh.refresh_token, refreshed.refresh_token);
            assert_eq!(after_refresh.client_id, "oaiapp_oversized");
            assert_eq!(
                after_refresh.ext_agent_host_id,
                "urn:uuid:33333333-3333-3333-3333-333333333333"
            );

            // 3. Sign-out clears tokens while keeping client_id & host_id; delete removes file.
            let mut signed_out = after_refresh.clone();
            signed_out.access_token = None;
            signed_out.refresh_token = None;
            signed_out.id_token = None;
            signed_out.expires_at_epoch_secs = 0;
            store_dpapi_record_in_dir(&dir, "chatgpt-main", &signed_out).unwrap();
            let after_signout = read_dpapi_record_from_dir(&dir, "chatgpt-main")
                .unwrap()
                .unwrap();
            assert!(after_signout.needs_reauth());
            assert_eq!(after_signout.client_id, "oaiapp_oversized");

            delete_dpapi_record_in_dir(&dir, "chatgpt-main").unwrap();
            assert!(
                read_dpapi_record_from_dir(&dir, "chatgpt-main")
                    .unwrap()
                    .is_none()
            );

            // 4. Migration safety: if saving to DPAPI fails, legacy data MUST NOT be cleared.
            let blocker_file = temp.path().join("blocked-dir");
            std::fs::write(&blocker_file, b"not a directory").unwrap();
            let mut legacy_cleared = false;
            let failed = migrate_legacy_record_in_dir(
                &blocker_file,
                "chatgpt-legacy",
                &oversized,
                || {
                    legacy_cleared = true;
                    Ok(())
                },
            );
            assert!(failed.is_err());
            assert!(
                !legacy_cleared,
                "legacy keyring data must never be cleared when DPAPI save fails"
            );

            // Retry after failure into a valid directory succeeds and clears legacy only after
            // read-back verification.
            let mut legacy_cleared_retry = false;
            migrate_legacy_record_in_dir(&dir, "chatgpt-legacy", &oversized, || {
                legacy_cleared_retry = true;
                Ok(())
            })
            .unwrap();
            assert!(legacy_cleared_retry);
            let migrated = read_dpapi_record_from_dir(&dir, "chatgpt-legacy")
                .unwrap()
                .unwrap();
            assert_eq!(migrated.access_token, oversized.access_token);
        }
    }
}
