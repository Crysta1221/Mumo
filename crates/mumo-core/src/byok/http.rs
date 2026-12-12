use std::time::Duration;

use reqwest::Client;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::Value;

use super::providers;
use super::types::{
    AuthMode, ERROR_PREFIX_CHATGPT_NOT_ELIGIBLE, ERROR_PREFIX_CHATGPT_USAGE_LIMIT,
    ERROR_PREFIX_CHATGPT_USAGE_UNAVAILABLE, ERROR_PREFIX_OAUTH_REAUTH, NameValuePair,
    OPENAI_OFFICIAL_BASE_URL, ProviderKind, tag_error,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
pub(in crate::byok) const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(20);

fn insert_header(map: &mut HeaderMap, name: &str, value: &str) -> Result<(), String> {
    let header_name = HeaderName::from_bytes(name.trim().as_bytes())
        .map_err(|_| format!("無効なヘッダー名です: {name}"))?;
    let header_value = HeaderValue::from_str(value.trim())
        .map_err(|_| format!("ヘッダー「{name}」の値に無効な文字が含まれています。"))?;
    map.insert(header_name, header_value);
    Ok(())
}

pub(super) fn build_request_headers(
    kind: ProviderKind,
    auth_mode: AuthMode,
    auth_header_name: Option<&str>,
    auth_header_prefix: Option<&str>,
    api_key: Option<&str>,
    custom_headers: &[NameValuePair],
) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();

    if auth_mode == AuthMode::OAuth {
        // ChatGPT OAuth (SIWC) must only send the official Bearer token; custom auth headers
        // and custom provider headers must never be applied.
        if let Some(key) = api_key {
            let mut value = HeaderValue::from_str(&format!("Bearer {}", key.trim()))
                .map_err(|_| "認証ヘッダーの構築に失敗しました。".to_string())?;
            value.set_sensitive(true);
            headers.insert(reqwest::header::AUTHORIZATION, value);
        }
        return Ok(headers);
    }

    if let Some((name, value)) = providers::protocol_header(kind) {
        insert_header(&mut headers, name, value)?;
    }

    if let Some(key) = api_key {
        match auth_mode {
            AuthMode::Default => {
                let (name, value) = providers::default_auth_header(kind, key);
                insert_header(&mut headers, name, &value)?
            }
            AuthMode::Bearer => {
                insert_header(&mut headers, "Authorization", &format!("Bearer {key}"))?
            }
            AuthMode::OAuth => unreachable!(),
            AuthMode::XApiKey => insert_header(&mut headers, "x-api-key", key)?,
            AuthMode::ApiKey => insert_header(&mut headers, "api-key", key)?,
            AuthMode::CustomHeader => {
                let header_name = auth_header_name
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "認証ヘッダー名を入力してください。".to_string())?;
                let prefix = auth_header_prefix.unwrap_or("");
                let full_value = format!("{prefix}{key}");
                insert_header(&mut headers, header_name, &full_value)?;
            }
            AuthMode::None => {}
        }
    }

    for pair in custom_headers {
        let name = pair.name.trim();
        if name.is_empty() {
            continue;
        }
        insert_header(&mut headers, name, &pair.value)?;
    }

    Ok(headers)
}

pub(super) fn build_query_pairs_for_auth(
    auth_mode: AuthMode,
    query_params: &[NameValuePair],
) -> Vec<(String, String)> {
    if auth_mode == AuthMode::OAuth {
        return Vec::new();
    }
    build_query_pairs(query_params)
}

pub(super) fn build_query_pairs(query_params: &[NameValuePair]) -> Vec<(String, String)> {
    query_params
        .iter()
        .filter_map(|pair| {
            let name = pair.name.trim();
            if name.is_empty() {
                None
            } else {
                Some((name.to_string(), pair.value.trim().to_string()))
            }
        })
        .collect()
}

pub(super) fn resolve_base_url(
    kind: ProviderKind,
    auth_mode: AuthMode,
    raw: &str,
) -> Result<String, String> {
    if auth_mode == AuthMode::OAuth {
        // SIWC ChatGPT plan usage is strictly locked to the official public OpenAI endpoint.
        return Ok(OPENAI_OFFICIAL_BASE_URL.to_string());
    }
    normalize_base_url(kind, raw)
}

pub(super) fn normalize_base_url(kind: ProviderKind, raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let resolved = if trimmed.is_empty() {
        providers::default_base_url(kind)
            .ok_or_else(|| "ベースURLを入力してください。".to_string())?
    } else {
        trimmed
    };

    if !(resolved.starts_with("http://") || resolved.starts_with("https://")) {
        return Err("ベースURLは http:// または https:// で始まる必要があります。".to_string());
    }
    Ok(resolved.to_string())
}

/// Follows redirects only when reqwest itself would have kept the secret
/// headers: its built-in stripping removes `Authorization`, cookies and
/// `WWW-Authenticate` on a host, port or scheme change, but `x-api-key`,
/// `api-key`, `x-goog-api-key` and `customHeaders` always survive. So a
/// same-origin redirect follows and any cross-origin redirect is stopped.
pub(super) fn redirect_policy() -> reqwest::redirect::Policy {
    const MAX_REDIRECTS: usize = 10;
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() > MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        // `previous().first()` is the original request URL; the policy runs after
        // the redirect layer pushes it into the visited list.
        let same_origin = attempt.previous().first().is_some_and(|start| {
            let next = attempt.url();
            next.host_str() == start.host_str()
                && next.port_or_known_default() == start.port_or_known_default()
                && next.scheme() == start.scheme()
        });
        if same_origin {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

pub(super) fn build_client(timeout: Duration) -> Result<Client, String> {
    Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(timeout)
        .redirect(redirect_policy())
        .build()
        .map_err(|e| format!("HTTPクライアントの初期化に失敗しました: {e}"))
}

pub(super) fn map_reqwest_error(err: &reqwest::Error) -> String {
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
    let payload: Value = serde_json::from_str(body).ok()?;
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
            format!("ChatGPT の認証に失敗しました（401）。設定から再サインインしてください。{suffix}"),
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

fn error_detail(body: &str) -> String {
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

pub(crate) fn is_local_url(base_url: &str) -> bool {
    reqwest::Url::parse(base_url).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && matches!(
                url.host_str(),
                Some("localhost" | "127.0.0.1" | "[::1]" | "0.0.0.0")
            )
    })
}

fn percent_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            _ => {
                out.push('%');
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0x0f) as usize] as char);
            }
        }
    }
    out
}

pub(super) fn append_query_params(url: &str, query: &[(String, String)]) -> String {
    if query.is_empty() {
        return url.to_string();
    }
    let mut out = url.to_string();
    let mut sep = if url.contains('?') { '&' } else { '?' };
    for (k, v) in query {
        out.push(sep);
        out.push_str(&percent_encode_component(k));
        out.push('=');
        out.push_str(&percent_encode_component(v));
        sep = '&';
    }
    out
}

pub(in crate::byok) async fn send_post_json(
    client: &Client,
    url: &str,
    headers: &HeaderMap,
    query: &[(String, String)],
    body: &Value,
) -> Result<Value, (Option<reqwest::StatusCode>, String)> {
    let full_url = append_query_params(url, query);
    let req = client.post(&full_url).headers(headers.clone()).json(body);

    let resp = req
        .send()
        .await
        .map_err(|e| (None, map_reqwest_error(&e)))?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err((Some(status), http_error_message(status, &body)));
    }
    resp.json::<Value>().await.map_err(|_| {
        (
            Some(status),
            "レスポンスの解析に失敗しました。互換エンドポイントか確認してください。".to_string(),
        )
    })
}

pub(in crate::byok) async fn send_get_json(
    client: &Client,
    url: &str,
    headers: &HeaderMap,
    query: &[(String, String)],
) -> Result<Value, (Option<reqwest::StatusCode>, String)> {
    let full_url = append_query_params(url, query);
    let req = client.get(&full_url).headers(headers.clone());

    let resp = req
        .send()
        .await
        .map_err(|e| (None, map_reqwest_error(&e)))?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err((Some(status), http_error_message(status, &body)));
    }
    resp.json::<Value>().await.map_err(|_| {
        (
            Some(status),
            "レスポンスの解析に失敗しました。互換エンドポイントか確認してください。".to_string(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use crate::test_http::{Response, serve};

    #[test]
    fn normalizes_urls_and_defaults() {
        assert_eq!(
            normalize_base_url(ProviderKind::Openai, "").unwrap(),
            "https://api.openai.com/v1"
        );
        assert_eq!(
            normalize_base_url(ProviderKind::Ollama, "http://localhost:11434/").unwrap(),
            "http://localhost:11434"
        );
        assert!(normalize_base_url(ProviderKind::OpenaiCompat, "").is_err());
        assert!(normalize_base_url(ProviderKind::OpenaiCompat, "localhost:1234").is_err());
    }

    #[test]
    fn builds_custom_auth_and_headers() {
        let custom = vec![
            NameValuePair {
                name: "OpenAI-Organization".to_string(),
                value: "org-123".to_string(),
            },
            NameValuePair {
                name: "".to_string(),
                value: "ignored".to_string(),
            },
        ];
        let headers = build_request_headers(
            ProviderKind::OpenaiCompat,
            AuthMode::CustomHeader,
            Some("X-Proxy-Key"),
            Some("Token "),
            Some("secret"),
            &custom,
        )
        .unwrap();
        assert_eq!(headers.get("x-proxy-key").unwrap(), "Token secret");
        assert_eq!(headers.get("openai-organization").unwrap(), "org-123");

        let none_headers = build_request_headers(
            ProviderKind::Anthropic,
            AuthMode::None,
            None,
            None,
            None,
            &[],
        )
        .unwrap();
        assert!(none_headers.get("x-api-key").is_none());
        assert_eq!(none_headers.get("anthropic-version").unwrap(), "2026-10-21");

        // Anthropic's own API takes the key as a bearer token; `x-api-key` is only its legacy form.
        let anthropic_headers = build_request_headers(
            ProviderKind::Anthropic,
            AuthMode::Default,
            None,
            None,
            Some("sk-ant-key"),
            &[],
        )
        .unwrap();
        assert_eq!(
            anthropic_headers.get("authorization").unwrap(),
            "Bearer sk-ant-key"
        );
        assert!(anthropic_headers.get("x-api-key").is_none());

        let anthropic_compat_headers = build_request_headers(
            ProviderKind::AnthropicCompat,
            AuthMode::Default,
            None,
            None,
            Some("gw-token"),
            &[],
        )
        .unwrap();
        assert_eq!(
            anthropic_compat_headers.get("authorization").unwrap(),
            "Bearer gw-token"
        );
        assert_eq!(
            anthropic_compat_headers.get("anthropic-version").unwrap(),
            "2023-06-01"
        );
    }

    #[test]
    fn builds_query_pairs_skipping_blank_names() {
        let pairs = build_query_pairs(&[
            NameValuePair {
                name: " api-version ".to_string(),
                value: " 2024-10-21 ".to_string(),
            },
            NameValuePair {
                name: "  ".to_string(),
                value: "ignored".to_string(),
            },
        ]);
        assert_eq!(
            pairs,
            vec![("api-version".to_string(), "2024-10-21".to_string())]
        );
        assert_eq!(
            append_query_params("https://example.com/models", &pairs),
            "https://example.com/models?api-version=2024-10-21"
        );
        assert_eq!(
            append_query_params("https://example.com/models?limit=100", &pairs),
            "https://example.com/models?limit=100&api-version=2024-10-21"
        );
    }

    #[test]
    fn shows_what_the_provider_said() {
        let message = http_error_message(
            reqwest::StatusCode::BAD_REQUEST,
            r#"{"error":{"message":"bad   model"}}"#,
        );
        assert!(
            message.contains("400") && message.contains("bad model"),
            "{message}"
        );
        assert_eq!(error_detail(r#"{"error":"plain"}"#), "plain");
        assert_eq!(error_detail("<html>Bad gateway</html>"), "");
        assert!(http_error_message(reqwest::StatusCode::UNAUTHORIZED, "").ends_with("ください。"));
    }

    fn secret_headers() -> HeaderMap {
        build_request_headers(
            ProviderKind::OpenaiCompat,
            AuthMode::XApiKey,
            None,
            None,
            Some("sk-test"),
            &[],
        )
        .unwrap()
    }

    #[tokio::test]
    async fn follows_a_same_origin_redirect_with_its_headers() {
        let (base, server) = serve(vec![
            Response::redirect("302 Found", "/models"),
            Response::json("200 OK", serde_json::json!({ "ok": true })),
        ])
        .await;
        let client = build_client(Duration::from_secs(10)).unwrap();
        let value =
            send_get_json(&client, &format!("{base}/chat"), &secret_headers(), &[]).await;
        assert_eq!(value.unwrap(), serde_json::json!({ "ok": true }));

        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 2);
        for request in requests {
            let head = request.head.to_ascii_lowercase();
            assert!(head.contains("x-api-key: sk-test"), "{head}");
        }
    }

    #[tokio::test]
    async fn stops_a_cross_origin_redirect_instead_of_leaking_headers() {
        // A closed port stands in for the redirect target: if the policy ever
        // followed cross-origin, the request would fail to connect instead of
        // returning the 302 response itself.
        let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let other_url = format!("http://{}", other.local_addr().unwrap());
        let (base, server) =
            serve(vec![Response::redirect("302 Found", format!("{other_url}/grab"))]).await;
        let client = build_client(Duration::from_secs(10)).unwrap();
        let result =
            send_get_json(&client, &format!("{base}/chat"), &secret_headers(), &[]).await;
        let (status, message) = result.unwrap_err();
        assert_eq!(status, Some(reqwest::StatusCode::FOUND), "{message}");
        assert!(message.contains("302"), "{message}");

        assert_eq!(server.await.unwrap().len(), 1);
    }

    #[test]
    fn oauth_locks_endpoint_and_ignores_custom_headers_and_query_params() {
        assert_eq!(
            resolve_base_url(
                ProviderKind::Openai,
                AuthMode::OAuth,
                "https://evil.proxy.example/v1"
            )
            .unwrap(),
            OPENAI_OFFICIAL_BASE_URL
        );

        let custom = vec![NameValuePair {
            name: "X-Custom-Leak".to_string(),
            value: "leak".to_string(),
        }];
        let headers = build_request_headers(
            ProviderKind::Openai,
            AuthMode::OAuth,
            Some("X-Override-Auth"),
            Some("Token "),
            Some("oauth-access-token"),
            &custom,
        )
        .unwrap();
        assert_eq!(headers.len(), 1);
        assert_eq!(
            headers.get("authorization").unwrap(),
            "Bearer oauth-access-token"
        );
        assert!(headers.get("x-custom-leak").is_none());
        assert!(headers.get("x-override-auth").is_none());

        let query = build_query_pairs_for_auth(
            AuthMode::OAuth,
            &[NameValuePair {
                name: "api-version".to_string(),
                value: "2025-01-01".to_string(),
            }],
        );
        assert!(query.is_empty());
    }

    #[test]
    fn classifies_siwc_structured_errors() {
        use crate::byok::types::ByokErrorKind;

        let limit_msg = http_error_message(
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            r#"{"error":{"code":"subscription_sharing_usage_limit_exceeded","message":"limit reached"}}"#,
        );
        assert_eq!(
            ByokErrorKind::classify(&limit_msg),
            ByokErrorKind::ChatGptUsageLimitReached
        );
        assert!(!ByokErrorKind::strip_prefix(&limit_msg).starts_with("MUMO_"));

        let unavail_msg = http_error_message(
            reqwest::StatusCode::SERVICE_UNAVAILABLE,
            r#"{"error":{"code":"subscription_sharing_usage_unavailable"}}"#,
        );
        assert_eq!(
            ByokErrorKind::classify(&unavail_msg),
            ByokErrorKind::ChatGptUsageUnavailable
        );

        let ineligible_msg = http_error_message(
            reqwest::StatusCode::FORBIDDEN,
            r#"{"error":{"code":"subscription_sharing_user_not_eligible"}}"#,
        );
        assert_eq!(
            ByokErrorKind::classify(&ineligible_msg),
            ByokErrorKind::ChatGptNotEligible
        );

        let reauth_msg = http_error_message(
            reqwest::StatusCode::UNAUTHORIZED,
            r#"{"error":{"code":"subscription_sharing_invalid_user"}}"#,
        );
        assert_eq!(
            ByokErrorKind::classify(&reauth_msg),
            ByokErrorKind::OAuthReauthRequired
        );

        // Non-OAuth provider returning 401 with `{"detail": "..."}` must NOT be misclassified
        // as a ChatGPT OAuth failure, whereas AuthMode::OAuth maps it to OAuthReauthRequired.
        let non_oauth_401 = http_error_message_for_auth(
            reqwest::StatusCode::UNAUTHORIZED,
            r#"{"detail":"Invalid API key"}"#,
            Some(AuthMode::Default),
        );
        assert_eq!(ByokErrorKind::classify(&non_oauth_401), ByokErrorKind::Other);
        assert!(!non_oauth_401.contains("ChatGPT"));

        let oauth_401 = http_error_message_for_auth(
            reqwest::StatusCode::UNAUTHORIZED,
            r#"{"detail":"invalid token"}"#,
            Some(AuthMode::OAuth),
        );
        assert_eq!(
            ByokErrorKind::classify(&oauth_401),
            ByokErrorKind::OAuthReauthRequired
        );
    }
}
