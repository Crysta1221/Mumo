use std::{net::IpAddr, time::Duration};

use reqwest::{Client, RequestBuilder, Response, StatusCode, Url, redirect::Policy};

use crate::tts::Connection;
use crate::tts::engine::Engine;

pub(super) const LIST_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(any(windows, test))]
pub(super) const SYNTH_TIMEOUT: Duration = Duration::from_secs(330);
pub(super) const JSON_LIMIT: usize = 4 * 1024 * 1024;
#[cfg(any(windows, test))]
pub(super) const AUDIO_LIMIT: usize = 32 * 1024 * 1024;

pub(super) fn loopback(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        host.eq_ignore_ascii_case("localhost")
            || host
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    })
}

pub(super) fn parse_url(value: &str) -> Result<Url, String> {
    let url = Url::parse(value.trim()).map_err(|_| "接続先 URL が正しくありません。")?;
    if !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("接続先 URL にはホストと必要なパスのみを指定してください。".into());
    }
    Ok(url)
}

pub(super) fn endpoint(connection: &Connection, parts: &[&str]) -> Result<Url, String> {
    let default = match connection.kind {
        Engine::Voicevox => "http://127.0.0.1:50021",
        Engine::Coeiroink => "http://127.0.0.1:50032",
        Engine::SpeechApi => "http://127.0.0.1:8088/v1",
        _ => return Err("このエンジンは接続先 URL を指定できません。".into()),
    };
    endpoint_from(connection.url.as_deref().unwrap_or(default), parts)
}

pub(super) fn endpoint_from(base: &str, parts: &[&str]) -> Result<Url, String> {
    let mut url = parse_url(base)?;
    match url.scheme() {
        "https" => {}
        "http" if loopback(&url) => {}
        _ => return Err("同じ PC 以外の接続先には HTTPS を指定してください。".into()),
    }
    url.path_segments_mut()
        .map_err(|_| "接続先のパスが正しくありません。")?
        .pop_if_empty()
        .extend(parts);
    Ok(url)
}

pub(super) fn client(url: &Url, limit: Duration) -> Result<Client, String> {
    let builder = Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(limit)
        .redirect(Policy::none());
    let builder = if loopback(url) {
        builder.no_proxy()
    } else {
        builder
    };
    builder
        .build()
        .map_err(|_| "読み上げ用の HTTP 接続を初期化できませんでした。".into())
}

pub(super) fn network_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "読み上げサーバーとの通信がタイムアウトしました。".into()
    } else if error.is_connect() {
        "読み上げサーバーに接続できませんでした。起動状態と URL を確認してください。".into()
    } else {
        "読み上げサーバーとの通信に失敗しました。".into()
    }
}

pub(super) async fn checked(request: RequestBuilder) -> Result<Response, String> {
    check_status(request.send().await.map_err(network_error)?)
}

pub(super) fn check_status(response: Response) -> Result<Response, String> {
    match response.status() {
        status if status.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(format!(
            "読み上げサーバーの認証に失敗しました（{}）。",
            response.status().as_u16()
        )),
        StatusCode::NOT_FOUND => {
            Err("読み上げ API が見つかりません（404）。URL やモデルを確認してください。".into())
        }
        StatusCode::TOO_MANY_REQUESTS => {
            Err("読み上げサーバーのリクエスト上限に達しました（429）。".into())
        }
        StatusCode::SERVICE_UNAVAILABLE => {
            Err("読み上げサーバーが準備中か混雑しています（503）。".into())
        }
        status => Err(format!(
            "読み上げサーバーがエラーを返しました（{}）。",
            status.as_u16()
        )),
    }
}

pub(super) async fn bounded(mut response: Response, limit: usize) -> Result<Vec<u8>, String> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err("読み上げサーバーの応答が大きすぎます。".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network_error)? {
        if chunk.len() > limit - bytes.len() {
            return Err("読み上げサーバーの応答が大きすぎます。".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(super) async fn response_json<T: serde::de::DeserializeOwned>(
    request: RequestBuilder,
    limit: usize,
) -> Result<T, String> {
    json_body(checked(request).await?, limit).await
}

pub(super) async fn json_body<T: serde::de::DeserializeOwned>(
    response: Response,
    limit: usize,
) -> Result<T, String> {
    let bytes = bounded(response, limit).await?;
    serde_json::from_slice(&bytes)
        .map_err(|_| "読み上げサーバーの応答形式が正しくありません。".into())
}

pub(super) fn bearer(request: RequestBuilder, api_key: Option<&str>) -> RequestBuilder {
    match api_key {
        Some(key) => request.bearer_auth(key),
        None => request,
    }
}
