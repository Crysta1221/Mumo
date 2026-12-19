//! Provider request configuration, transport, and bounded response reads.

use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde_json::Value;

use crate::net::{BodyError, is_loopback_host, read_bounded};

use super::providers;
use super::types::{AuthMode, NameValuePair, OPENAI_OFFICIAL_BASE_URL, ProviderKind};

mod errors;

pub(super) use errors::{RequestError, map_reqwest_error, siwc_error_from_code};
use errors::{http_error_message_for_auth, rejects_temperature};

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

pub(crate) fn is_loopback_url(base_url: &str) -> bool {
    reqwest::Url::parse(base_url)
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && is_loopback_host(&url))
}

/// A routing hint only: the wildcard bind address is not a loopback address.
pub(crate) fn is_local_url(base_url: &str) -> bool {
    reqwest::Url::parse(base_url).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && (is_loopback_host(&url) || url.host_str() == Some("0.0.0.0"))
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

const ERROR_BODY_LIMIT: usize = 64 * 1024;
const JSON_BODY_LIMIT: usize = 16 * 1024 * 1024;

/// All provider GETs, completions and streaming requests cross this boundary.
pub(super) async fn send_request(
    request: RequestBuilder,
    auth_mode: AuthMode,
) -> Result<Response, RequestError> {
    let response = request
        .send()
        .await
        .map_err(|err| RequestError::new(None, map_reqwest_error(&err)))?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let bytes = read_bounded(response, ERROR_BODY_LIMIT)
        .await
        .unwrap_or_default();
    let body = String::from_utf8_lossy(&bytes);
    Err(RequestError {
        status: Some(status),
        message: http_error_message_for_auth(status, &body, Some(auth_mode)),
        rejects_temperature: rejects_temperature(status, &body),
    })
}

pub(super) async fn read_json(response: Response) -> Result<Value, String> {
    let bytes = read_bounded(response, JSON_BODY_LIMIT)
        .await
        .map_err(|err| match err {
            BodyError::TooLarge => "プロバイダーの応答が大きすぎます。".to_string(),
            BodyError::Network(err) => map_reqwest_error(&err),
        })?;
    serde_json::from_slice(&bytes).map_err(|_| {
        "レスポンスの解析に失敗しました。互換エンドポイントか確認してください。".to_string()
    })
}

/// The authenticated transport for a single model-discovery or generation operation.
#[derive(Clone, Copy)]
pub(super) struct ProviderClient<'a> {
    pub client: &'a Client,
    pub headers: &'a HeaderMap,
    pub query: &'a [(String, String)],
    pub auth_mode: AuthMode,
}

impl ProviderClient<'_> {
    pub(super) fn post(self, url: &str, body: &Value) -> RequestBuilder {
        self.client
            .post(append_query_params(url, self.query))
            .headers(self.headers.clone())
            .json(body)
    }

    pub(super) async fn get_json(self, url: &str) -> Result<Value, RequestError> {
        let request = self
            .client
            .get(append_query_params(url, self.query))
            .headers(self.headers.clone());
        let response = send_request(request, self.auth_mode)
            .await
            .map_err(|mut error| {
                if error.status == Some(StatusCode::UNAUTHORIZED)
                    && !matches!(self.auth_mode, AuthMode::None | AuthMode::OAuth)
                {
                    error.message = super::types::tag_error(
                        super::types::ERROR_PREFIX_API_KEY_REJECTED,
                        error.message,
                    );
                }
                error
            })?;
        let status = response.status();
        read_json(response)
            .await
            .map_err(|message| RequestError::new(Some(status), message))
    }

    pub(super) async fn models_json(
        self,
        url: &str,
        fallback: Option<&str>,
    ) -> Result<Value, String> {
        match self.get_json(url).await {
            Ok(value) => Ok(value),
            Err(error) => {
                if error.status == Some(StatusCode::NOT_FOUND)
                    && let Some(fallback) = fallback
                {
                    self.get_json(fallback).await.map_err(|err| err.message)
                } else {
                    Err(error.message)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
