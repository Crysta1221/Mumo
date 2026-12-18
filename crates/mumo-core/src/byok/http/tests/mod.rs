use super::errors::{error_detail, http_error_message};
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
    let value = ProviderClient {
        client: &client,
        headers: &secret_headers(),
        query: &[],
        auth_mode: AuthMode::XApiKey,
    }
    .get_json(&format!("{base}/chat"))
    .await;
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
    let (base, server) = serve(vec![Response::redirect(
        "302 Found",
        format!("{other_url}/grab"),
    )])
    .await;
    let client = build_client(Duration::from_secs(10)).unwrap();
    let result = ProviderClient {
        client: &client,
        headers: &secret_headers(),
        query: &[],
        auth_mode: AuthMode::XApiKey,
    }
    .get_json(&format!("{base}/chat"))
    .await;
    let RequestError {
        status, message, ..
    } = result.unwrap_err();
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
    assert_eq!(
        ByokErrorKind::classify(&non_oauth_401),
        ByokErrorKind::Other
    );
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

#[test]
fn distinguishes_loopback_from_a_wildcard_bind_address() {
    for base in [
        "http://localhost:11434",
        "https://127.0.0.2/v1",
        "http://[::1]",
    ] {
        assert!(is_loopback_url(base), "{base}");
    }
    assert!(is_local_url("http://0.0.0.0"));
    for base in ["http://0.0.0.0", "https://example.com", "file://localhost/"] {
        assert!(!is_loopback_url(base), "{base}");
    }
}

#[test]
fn retry_requires_a_specific_temperature_rejection() {
    for body in [
        r#"{"error":{"code":"unsupported_value","param":"temperature"}}"#,
        r#"{"error":{"message":"Unsupported parameter: 'temperature'."}}"#,
        "This model does not support temperature.",
        "Temperature is not supported with this model.",
    ] {
        assert!(rejects_temperature(StatusCode::BAD_REQUEST, body), "{body}");
        assert!(
            rejects_temperature(StatusCode::UNPROCESSABLE_ENTITY, body),
            "{body}"
        );
        assert!(!rejects_temperature(StatusCode::TOO_MANY_REQUESTS, body));
        assert!(!rejects_temperature(
            StatusCode::INTERNAL_SERVER_ERROR,
            body
        ));
        assert!(!rejects_temperature(StatusCode::UNAUTHORIZED, body));
    }
    for body in [
        r#"{"error":{"param":"top_p","message":"temperature is not supported"}}"#,
        r#"{"error":{"param":"max_tokens","code":"unsupported_parameter"}}"#,
        "Invalid model; temperature parameter was 0.2.",
        "Unsupported parameter: max_temperature",
        "Temperature is high, try again later.",
    ] {
        assert!(
            !rejects_temperature(StatusCode::BAD_REQUEST, body),
            "{body}"
        );
    }
}

#[tokio::test]
async fn model_discovery_propagates_auth_mode_to_http_errors() {
    use crate::byok::types::ByokErrorKind;
    for (auth_mode, expected) in [
        (AuthMode::OAuth, ByokErrorKind::OAuthReauthRequired),
        (AuthMode::Default, ByokErrorKind::ApiKeyRejected),
        (AuthMode::None, ByokErrorKind::Other),
    ] {
        let (url, server) = serve(vec![Response::json(
            "401 Unauthorized",
            serde_json::json!({"detail": "session expired"}),
        )])
        .await;
        let client = build_client(Duration::from_secs(5)).unwrap();
        let err = ProviderClient {
            client: &client,
            headers: &HeaderMap::new(),
            query: &[],
            auth_mode,
        }
        .get_json(&url)
        .await
        .unwrap_err();
        assert_eq!(ByokErrorKind::classify(&err.message), expected);
        assert!(!err.rejects_temperature);
        assert_eq!(server.await.unwrap().len(), 1);
    }
}
