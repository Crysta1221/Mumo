use std::{sync::OnceLock, time::Duration};

use reqwest::{Client, RequestBuilder, Response, StatusCode, Url, redirect::Policy};

pub(super) use crate::net::is_loopback_host as loopback;
use crate::tts::{Connection, engine::Address};

pub(super) const LIST_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(any(windows, test))]
pub(super) const SYNTH_TIMEOUT: Duration = Duration::from_secs(330);
pub(super) const JSON_LIMIT: usize = 4 * 1024 * 1024;
#[cfg(any(windows, test))]
pub(super) const AUDIO_LIMIT: usize = 32 * 1024 * 1024;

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

impl Address {
    /// The editor offers plain HTTP for local engines; existing loopback TLS
    /// configurations remain usable at runtime.
    pub fn accepts(self, raw: &str) -> bool {
        let raw = raw.trim();
        if !raw.contains("://") || raw.chars().any(char::is_whitespace) {
            return false;
        }
        parse_url(raw).is_ok_and(|url| match self {
            Self::LocalHttp => url.scheme() == "http" && loopback(&url),
            Self::Http => valid_web_endpoint(&url),
        })
    }
}

fn valid_web_endpoint(url: &Url) -> bool {
    url.scheme() == "https" || (url.scheme() == "http" && loopback(url))
}

pub(super) fn endpoint(connection: &Connection, parts: &[&str]) -> Result<Url, String> {
    let settings = connection.kind.spec().settings;
    let Some(address) = settings.address else {
        return Err("このエンジンは接続先 URL を指定できません。".into());
    };
    let base = connection
        .url
        .as_deref()
        .or(settings.default_url)
        .ok_or("接続先 URL を指定してください。")?;
    let url = parse_url(base)?;
    if matches!(address, Address::LocalHttp) && !loopback(&url) {
        return Err(
            "このエンジンは同じ PC 上の接続先（localhost / 127.0.0.1）のみ指定できます。".into(),
        );
    }
    endpoint_from_url(url, parts)
}

pub(super) fn endpoint_from(base: &str, parts: &[&str]) -> Result<Url, String> {
    endpoint_from_url(parse_url(base)?, parts)
}

fn endpoint_from_url(mut url: Url, parts: &[&str]) -> Result<Url, String> {
    if !valid_web_endpoint(&url) {
        return Err("同じ PC 以外の接続先には HTTPS を指定してください。".into());
    }
    url.path_segments_mut()
        .map_err(|_| "接続先のパスが正しくありません。")?
        .pop_if_empty()
        .extend(parts);
    Ok(url)
}

fn build_client(is_loopback: bool, limit: Duration) -> Result<Client, String> {
    let builder = Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(limit)
        .redirect(Policy::none());
    let builder = if is_loopback {
        builder.no_proxy()
    } else {
        builder
    };
    builder
        .build()
        .map_err(|_| "読み上げ用の HTTP 接続を初期化できませんでした。".into())
}

pub(super) fn client(url: &Url, limit: Duration) -> Result<Client, String> {
    let is_loopback = loopback(url);
    let slot = if limit == LIST_TIMEOUT {
        static LOOPBACK: OnceLock<Result<Client, String>> = OnceLock::new();
        static REMOTE: OnceLock<Result<Client, String>> = OnceLock::new();
        Some(if is_loopback { &LOOPBACK } else { &REMOTE })
    } else {
        #[cfg(any(windows, test))]
        if limit == SYNTH_TIMEOUT {
            static LOOPBACK: OnceLock<Result<Client, String>> = OnceLock::new();
            static REMOTE: OnceLock<Result<Client, String>> = OnceLock::new();
            Some(if is_loopback { &LOOPBACK } else { &REMOTE })
        } else {
            None
        }
        #[cfg(not(any(windows, test)))]
        None
    };
    match slot {
        Some(slot) => slot
            .get_or_init(|| build_client(is_loopback, limit))
            .clone(),
        None => build_client(is_loopback, limit),
    }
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

pub(super) async fn bounded(response: Response, limit: usize) -> Result<Vec<u8>, String> {
    use crate::net::{BodyError, read_bounded};

    read_bounded(response, limit)
        .await
        .map_err(|err| match err {
            BodyError::TooLarge => "読み上げサーバーの応答が大きすぎます。".into(),
            BodyError::Network(err) => network_error(err),
        })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::engine::Engine;

    fn connection(kind: Engine, url: &str) -> Connection {
        Connection {
            id: "test".into(),
            name: "test".into(),
            kind,
            url: Some(url.into()),
            model: None,
        }
    }

    #[test]
    fn editor_and_runtime_share_parsing_and_loopback_rules() {
        for raw in [
            "http://localhost",
            "http://[::1]:8080/v1",
            "http://127.0.0.2",
        ] {
            assert!(Address::LocalHttp.accepts(raw));
            assert!(Address::Http.accepts(raw));
        }
        for raw in [
            "http://example.com",
            "http://localhost?query",
            "http://user@localhost",
            "http://localhost/#test",
            "http://localhost/a b",
            "file://localhost/",
        ] {
            assert!(!Address::Http.accepts(raw));
            assert!(!Address::LocalHttp.accepts(raw));
        }
        assert!(Address::Http.accepts("https://example.com/v1"));
        assert!(!Address::LocalHttp.accepts("https://localhost"));
        let saved = connection(Engine::Coeiroink, "https://localhost");
        assert!(endpoint(&saved, &["v1", "speakers"]).is_ok());
    }

    #[test]
    fn local_http_rejects_non_loopback_urls() {
        let https_remote = connection(Engine::Coeiroink, "https://example.com");
        assert!(endpoint(&https_remote, &["v1", "speakers"]).is_err());

        let http_remote = connection(Engine::Coeiroink, "http://192.168.1.10:50032");
        assert!(endpoint(&http_remote, &["v1", "speakers"]).is_err());

        let local_ip = connection(Engine::Coeiroink, "http://127.0.0.1:50032");
        assert_eq!(
            endpoint(&local_ip, &["v1", "speakers"]).unwrap().as_str(),
            "http://127.0.0.1:50032/v1/speakers"
        );

        let local_host = connection(Engine::Coeiroink, "http://localhost:50032");
        assert_eq!(
            endpoint(&local_host, &["v1", "speakers"]).unwrap().as_str(),
            "http://localhost:50032/v1/speakers"
        );
    }

    #[test]
    fn remote_http_allows_https_and_rejects_remote_plain_http() {
        let https_remote = connection(Engine::SpeechApi, "https://example.com/v1");
        assert_eq!(
            endpoint(&https_remote, &["audio", "speech"])
                .unwrap()
                .as_str(),
            "https://example.com/v1/audio/speech"
        );

        let http_remote = connection(Engine::SpeechApi, "http://example.com/v1");
        assert!(endpoint(&http_remote, &["audio", "speech"]).is_err());
    }
}
