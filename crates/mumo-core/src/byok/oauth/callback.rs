use std::collections::HashMap;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;

use super::types::OAuthCredentialRecord;
use super::{
    AGENT_NAME_HINT, AUTH_TIMEOUT, AUTHORIZE_ENDPOINT, CALLBACK_PATH, DYNAMIC_CLIENT_ID,
    RESOURCE_URI, SCOPES,
};

const QUERY_ENCODE_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

pub(super) fn random_url_token() -> String {
    let mut bytes = [0u8; 32];
    let a = *Uuid::new_v4().as_bytes();
    let b = *Uuid::new_v4().as_bytes();
    bytes[..16].copy_from_slice(&a);
    bytes[16..].copy_from_slice(&b);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub(super) fn pkce_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

pub(super) fn encode_query(params: &[(&str, &str)]) -> String {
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

pub(super) fn build_authorize_url(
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

pub(super) fn parse_query_map(query: &str) -> HashMap<String, String> {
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

pub(super) async fn wait_for_callback(
    listener: TcpListener,
    expected_state: &str,
) -> Result<HashMap<String, String>, String> {
    wait_with_limits(
        listener,
        expected_state,
        AUTH_TIMEOUT,
        std::time::Duration::from_secs(2),
    )
    .await
}

async fn wait_with_limits(
    listener: TcpListener,
    expected_state: &str,
    total: std::time::Duration,
    per_connection: std::time::Duration,
) -> Result<HashMap<String, String>, String> {
    let deadline = tokio::time::Instant::now() + total;
    let expired = "サインインがタイムアウトしました。もう一度お試しください。";
    loop {
        if tokio::time::Instant::now() >= deadline {
            return Err(expired.into());
        }
        let (mut stream, _) = tokio::time::timeout_at(deadline, listener.accept())
            .await
            .map_err(|_| expired.to_string())?
            .map_err(|e| format!("ローカルコールバックの待機に失敗しました: {e}"))?;
        let limit = deadline.min(tokio::time::Instant::now() + per_connection);
        let Ok(Some(params)) =
            tokio::time::timeout_at(limit, read_callback(&mut stream, expected_state)).await
        else {
            continue;
        };
        return Ok(params);
    }
}

async fn read_callback(
    stream: &mut tokio::net::TcpStream,
    expected_state: &str,
) -> Option<HashMap<String, String>> {
    let mut buf = [0; 8192];
    let mut used = 0;
    let first_line = loop {
        let n = stream.read(&mut buf[used..]).await.ok()?;
        if n == 0 {
            return None;
        }
        used += n;
        if let Some(end) = buf[..used].iter().position(|&b| b == b'\n') {
            break std::str::from_utf8(&buf[..end]).ok()?;
        }
    };
    let mut fields = first_line.split_ascii_whitespace();
    let method = fields.next()?;
    let target = fields.next()?;
    let version = fields.next()?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let params = parse_query_map(query);
    let ok = !params.contains_key("error");
    if method != "GET"
        || !version.starts_with("HTTP/")
        || path != CALLBACK_PATH
        || params.get("state").map(String::as_str) != Some(expected_state)
        || (ok && params.get("code").is_none_or(|code| code.trim().is_empty()))
    {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
        return None;
    }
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
    Some(params)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::net::TcpStream;

    #[tokio::test]
    async fn ignores_stalled_and_unrelated_connections_then_reads_split_callback() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(wait_with_limits(
            listener,
            "good",
            Duration::from_secs(3),
            Duration::from_millis(200),
        ));
        let _idle = TcpStream::connect(addr).await.unwrap();
        for query in ["state=bad&code=x", "state=good"] {
            let mut stream = TcpStream::connect(addr).await.unwrap();
            stream
                .write_all(format!("GET /auth/callback?{query} HTTP/1.1\r\n\r\n").as_bytes())
                .await
                .unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).await.unwrap();
            assert!(reply.starts_with("HTTP/1.1 404"));
        }
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(b"GET /auth/callback?state=good&co")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        stream.write_all(b"de=y HTTP/1.1\r\n\r\n").await.unwrap();
        assert_eq!(task.await.unwrap().unwrap()["code"], "y");
    }

    #[tokio::test]
    async fn total_timeout_bounds_a_stalled_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let _idle = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let result = tokio::time::timeout(
            Duration::from_secs(1),
            wait_with_limits(
                listener,
                "good",
                Duration::from_millis(50),
                Duration::from_secs(5),
            ),
        )
        .await
        .unwrap();
        assert!(result.unwrap_err().contains("タイムアウト"));
    }
}
