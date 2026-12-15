//! Classifies provider response errors for display, retry and sign-in recovery.

use reqwest::StatusCode;
use serde_json::Value;

use crate::byok::types::{
    AuthMode, ERROR_PREFIX_CHATGPT_NOT_ELIGIBLE, ERROR_PREFIX_CHATGPT_USAGE_LIMIT,
    ERROR_PREFIX_CHATGPT_USAGE_UNAVAILABLE, ERROR_PREFIX_OAUTH_REAUTH, tag_error,
};

pub(in crate::byok) fn map_reqwest_error(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        "接続がタイムアウトしました。サーバーの稼働状況やネットワークを確認してください。"
            .to_string()
    } else if err.is_connect() {
        "サーバーに接続できませんでした。ベースURLやローカルサーバーの起動状態を確認してください。"
            .to_string()
    } else {
        "通信中にエラーが発生しました。ネットワーク設定を確認してください。".to_string()
    }
}

fn map_http_status(status: reqwest::StatusCode) -> String {
    match status.as_u16() {
        401 => "認証に失敗しました（401）。APIキーを確認してください。".to_string(),
        403 => "アクセスが拒否されました（403）。APIキーの権限を確認してください。".to_string(),
        404 => "エンドポイントが見つかりません（404）。ベースURLを確認してください。".to_string(),
        429 => {
            "リクエスト上限に達しました（429）。しばらく待ってから再試行してください。".to_string()
        }
        code if code >= 500 => format!("サーバーエラーが発生しました（{code}）。"),
        code => format!("HTTPエラーが発生しました（{code}）。"),
    }
}

/// The status message with what the provider said, which is what tells a wrong model or parameter from a wrong key.
#[cfg(test)]
pub(super) fn http_error_message(status: reqwest::StatusCode, body: &str) -> String {
    http_error_message_for_auth(status, body, None)
}

pub(in crate::byok) fn http_error_message_for_auth(
    status: reqwest::StatusCode,
    body: &str,
    auth_mode: Option<AuthMode>,
) -> String {
    if let Some(siwc_msg) = siwc_error_message(status, body, auth_mode) {
        return siwc_msg;
    }
    if status == reqwest::StatusCode::FORBIDDEN
        && let Some(hint) = forbidden_hint(body)
    {
        return hint;
    }
    let base = map_http_status(status);
    let detail = error_detail(body);
    if detail.is_empty() {
        base
    } else {
        format!("{base}（{detail}）")
    }
}

/// Formats structured OpenAI SIWC (ChatGPT plan usage) error responses by exact machine-readable
/// `error.code` per https://developers.openai.com/siwc/token-sharing-open-source/errors-and-recovery.
pub(in crate::byok) fn siwc_error_from_code(code: &str, detail: Option<&str>) -> Option<String> {
    let suffix = detail
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("（{s}）"))
        .unwrap_or_default();
    match code {
        "subscription_sharing_usage_limit_exceeded" => Some(tag_error(
            ERROR_PREFIX_CHATGPT_USAGE_LIMIT,
            format!(
                "ChatGPT プランの利用上限に達しました。ChatGPT 設定の「利用状況」から上限設定を確認してください。{suffix}"
            ),
        )),
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => {
            Some(tag_error(
                ERROR_PREFIX_CHATGPT_USAGE_UNAVAILABLE,
                format!(
                    "ChatGPT プランの利用状況を一時的に確認できませんでした。しばらく待ってから再試行してください。{suffix}"
                ),
            ))
        }
        "subscription_sharing_user_not_eligible" => Some(tag_error(
            ERROR_PREFIX_CHATGPT_NOT_ELIGIBLE,
            format!(
                "この ChatGPT アカウントまたはワークスペースではプラン共有を利用できません。{suffix}"
            ),
        )),
        "subscription_sharing_invalid_user" => Some(tag_error(
            ERROR_PREFIX_OAUTH_REAUTH,
            format!(
                "ChatGPT の認証状態を確認できませんでした。設定から再サインインしてください。{suffix}"
            ),
        )),
        "chatpass_v2_scope_not_authorized" | "chatpass_v2_invalid_authorization_context" => {
            Some(tag_error(
                ERROR_PREFIX_OAUTH_REAUTH,
                format!(
                    "ChatGPT プラン利用の権限が認可されていません。設定から再サインインして権限を許可してください。{suffix}"
                ),
            ))
        }
        "subscription_sharing_unsupported_capability" => Some(format!(
            "この機能またはパラメーターは ChatGPT プラン利用ではサポートされていません。{suffix}"
        )),
        "subscription_sharing_route_not_supported" => Some(format!(
            "このエンドポイントは ChatGPT プラン利用ではサポートされていません。{suffix}"
        )),
        _ => None,
    }
}

fn siwc_error_message(
    status: reqwest::StatusCode,
    body: &str,
    auth_mode: Option<AuthMode>,
) -> Option<String> {
    let payload: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let code = payload
        .pointer("/error/code")
        .or_else(|| payload.get("code"))
        .and_then(Value::as_str);
    let param = payload
        .pointer("/error/param")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let detail = payload
        .pointer("/error/message")
        .and_then(Value::as_str)
        .or_else(|| payload.get("detail").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let combined_detail = match (param, detail) {
        (Some(p), Some(d)) => Some(format!("{p}: {d}")),
        (Some(p), None) => Some(p.to_string()),
        (None, Some(d)) => Some(d.to_string()),
        (None, None) => None,
    };
    if let Some(code) = code
        && let Some(msg) = siwc_error_from_code(code, combined_detail.as_deref())
    {
        return Some(msg);
    }
    // Direct-route admission errors on ChatGPT OAuth can return `{"detail":"..."}` with 401.
    // Strictly gate on `AuthMode::OAuth` so non-OAuth providers (e.g., FastAPI/OpenAI-compat)
    // returning `{"detail":"..."}` are never misclassified as ChatGPT OAuth failures.
    if auth_mode == Some(AuthMode::OAuth) && status == reqwest::StatusCode::UNAUTHORIZED {
        let suffix = payload
            .get("detail")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|d| format!("（{d}）"))
            .unwrap_or_default();
        return Some(tag_error(
            ERROR_PREFIX_OAUTH_REAUTH,
            format!(
                "ChatGPT の認証に失敗しました（401）。設定から再サインインしてください。{suffix}"
            ),
        ));
    }
    None
}

fn forbidden_hint(body: &str) -> Option<String> {
    let payload: Value = serde_json::from_str(body).ok()?;
    let error = payload.get("error")?;
    let hint_for = |reason: &str| {
        let hint = match reason {
            "FREE_TIER_VERIFICATION_REQUIRED" => {
                "Gemini API の無料枠を使うには、Google AI Studio の「プロジェクト」で対象プロジェクトを確認してください。"
            }
            "SERVICE_DISABLED" => {
                "Google Cloud の「API とサービス」で、キーを発行したプロジェクトの対象 API を有効にしてください。"
            }
            "API_KEY_SERVICE_BLOCKED" => {
                "Google Cloud のキーの API 制限で、接続先の API が許可されているか確認してください。"
            }
            "API_KEY_IP_ADDRESS_BLOCKED" => {
                "API キーの IP アドレス制限に、現在の接続元が含まれているか確認してください。"
            }
            "API_KEY_HTTP_REFERRER_BLOCKED" => {
                "キーのウェブサイト制限で拒否されました。Mumo の接続はデスクトップアプリから送信されます。"
            }
            "BILLING_DISABLED" => {
                "Google Cloud で対象プロジェクトに紐づく請求先アカウントの状態を確認してください。"
            }
            _ => return None,
        };
        Some(format!("{hint}（403 / {reason}）"))
    };

    let code = error.get("code").and_then(Value::as_str).and_then(hint_for);
    let details = error.get("details").and_then(Value::as_array);
    code.or_else(|| {
        details?
            .iter()
            .filter_map(|detail| detail.get("reason").and_then(Value::as_str))
            .find_map(hint_for)
    })
    .or_else(|| {
        // The Gemini verification error can also carry the verification URL in its message.
        if error
            .get("message")?
            .as_str()?
            .contains("https://aistudio.google.com/verify?project=")
        {
            hint_for("FREE_TIER_VERIFICATION_REQUIRED")
        } else {
            None
        }
    })
}

pub(super) fn error_detail(body: &str) -> String {
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|val| {
            val.pointer("/error/message")
                .and_then(Value::as_str)
                .or_else(|| val.get("error").and_then(Value::as_str))
                .or_else(|| val.get("message").and_then(Value::as_str))
                .map(str::to_string)
        })
        .unwrap_or_else(|| body.trim().to_string());
    // A proxy's error page is not worth showing.
    if detail.starts_with('<') {
        return String::new();
    }
    detail
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(240)
        .collect()
}

#[derive(Debug)]
pub(in crate::byok) struct RequestError {
    pub status: Option<StatusCode>,
    pub message: String,
    pub rejects_temperature: bool,
}

impl RequestError {
    pub(super) fn new(status: Option<StatusCode>, message: String) -> Self {
        Self {
            status,
            message,
            rejects_temperature: false,
        }
    }
}

/// Only the initial HTTP rejection can authorize a retry. Neither an SSE
/// failure nor arbitrary provider text is proof of unsupported sampling.
pub(super) fn rejects_temperature(status: StatusCode, body: &str) -> bool {
    if !matches!(
        status,
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY
    ) {
        return false;
    }
    let parsed = serde_json::from_str::<Value>(body).ok();
    let error = parsed
        .as_ref()
        .map(|value| value.get("error").unwrap_or(value));
    if let Some(param) = error.and_then(|e| e.get("param")).and_then(Value::as_str) {
        if !param.eq_ignore_ascii_case("temperature") {
            return false;
        }
        if matches!(
            error.and_then(|e| e.get("code")).and_then(Value::as_str),
            Some("unsupported_parameter" | "unsupported_value" | "unknown_parameter")
        ) {
            return true;
        }
    }
    let detail = error.and_then(|e| {
        e.get("message")
            .or_else(|| e.get("detail"))
            .and_then(Value::as_str)
            .or_else(|| e.as_str())
    });
    let detail = match (detail, parsed.is_some()) {
        (Some(detail), _) => detail,
        (None, false) => body,
        (None, true) => return false,
    };
    let words = detail
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    let padded = format!(" {words} ");
    [
        " unsupported parameter temperature ",
        " unsupported value temperature ",
        " unknown parameter temperature ",
        " unrecognized parameter temperature ",
        " temperature is not supported ",
        " temperature parameter is not supported ",
        " temperature is unsupported ",
        " temperature is not allowed ",
        " temperature not supported ",
        " temperature does not support ",
        " does not support temperature ",
        " does not support the temperature ",
        " temperature only supports ",
    ]
    .iter()
    .any(|phrase| padded.contains(phrase))
}
