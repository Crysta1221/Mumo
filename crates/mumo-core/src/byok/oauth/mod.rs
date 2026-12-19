//! Sign in with ChatGPT (OpenAI OAuth 2.0 + PKCE + Dynamic Agent Registration)
//! for using a user's ChatGPT subscription with the public OpenAI Responses API.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::types::OPENAI_OFFICIAL_BASE_URL;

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
const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const AUTH_TIMEOUT: Duration = Duration::from_secs(300);
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const REFRESH_LEEWAY_SECS: u64 = 60;
const CLOCK_SKEW_SECS: u64 = 60;
const JWKS_CACHE_TTL_SECS: u64 = 3600;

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

mod callback;
mod flow;
mod jwt;
mod store;
mod types;

pub use flow::{resolve_oauth_access_token, sign_out_chatgpt_oauth, start_chatgpt_oauth};
pub use store::{delete_oauth_credentials, oauth_status, read_oauth_record};
pub use types::{OAuthConnectionState, OAuthCredentialRecord, OAuthStatus};

#[cfg(test)]
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
#[cfg(test)]
use callback::{build_authorize_url, parse_query_map, pkce_challenge};
#[cfg(test)]
use flow::parse_and_validate_usage_scopes;
#[cfg(test)]
use jwt::{JwkKey, verify_id_token_with_keys};
#[cfg(test)]
use serde_json::Value;
#[cfg(test)]
use sha2::{Digest, Sha256};
#[cfg(all(test, windows))]
use store::{
    delete_dpapi_record_in_dir, dpapi_record_path, migrate_legacy_record_in_dir,
    read_dpapi_record_from_dir, store_dpapi_record_in_dir,
};

#[cfg(test)]
mod tests;
