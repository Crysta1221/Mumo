use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::Value;
use tokio::net::TcpListener;

use crate::byok::http::build_client;
use crate::byok::types::{ERROR_PREFIX_OAUTH_REAUTH, tag_error};

use super::callback::{
    build_authorize_url, encode_query, pkce_challenge, random_url_token, wait_for_callback,
};
use super::jwt::verify_id_token_online;
use super::store::{load_or_create_host_id, read_oauth_record, store_oauth_record};
use super::types::{OAuthCredentialRecord, OAuthStatus};
use super::{
    CALLBACK_PATH, DYNAMIC_CLIENT_ID, HTTP_TIMEOUT, ISSUER, REFRESH_LEEWAY_SECS,
    REQUIRED_USAGE_SCOPE, RESOURCE_URI, REVOCATION_ENDPOINT, TOKEN_ENDPOINT, now_epoch_secs,
    validate_provider_id,
};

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

/// Validates granted scopes strictly from the token endpoint response (never trusting query
/// callback scopes alone for authorization decisions).
pub(super) fn parse_and_validate_usage_scopes(token_json: &Value) -> Result<Vec<String>, String> {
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

    let issued_client_id =
        if let Some(existing_rec) = existing.as_ref().filter(|r| !r.client_id.trim().is_empty()) {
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
        .map_err(|_| {
            "トークン交換に失敗しました。ネットワーク接続を確認してください。".to_string()
        })?;

    let status = resp.status();
    let body_text = resp
        .text()
        .await
        .map_err(|_| "トークン応答の読み込みに失敗しました。".to_string())?;
    if !status.is_success() {
        let (code, desc) = sanitized_oauth_error_detail(&body_text);
        return Err(match (code.is_empty(), desc) {
            (false, Some(d)) => {
                format!(
                    "トークン交換に失敗しました (HTTP {} / {code}): {d}",
                    status.as_u16()
                )
            }
            (false, None) => {
                format!(
                    "トークン交換に失敗しました (HTTP {} / {code})。",
                    status.as_u16()
                )
            }
            (true, Some(d)) => {
                format!("トークン交換に失敗しました (HTTP {}): {d}", status.as_u16())
            }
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
                format!(
                    "トークンの更新に失敗しました (HTTP {} / {err_code}): {d}",
                    status.as_u16()
                )
            }
            (false, None) => {
                format!(
                    "トークンの更新に失敗しました (HTTP {} / {err_code})。",
                    status.as_u16()
                )
            }
            (true, Some(d)) => {
                format!(
                    "トークンの更新に失敗しました (HTTP {}): {d}",
                    status.as_u16()
                )
            }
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
