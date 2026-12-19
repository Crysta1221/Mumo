use super::*;
use crate::test_http::{Response, serve};
use serde_json::{Value, json};

fn request() -> Request {
    serde_json::from_value(json!({
        "id": "job", "connection": {"id": "fixture", "name": "Test", "kind": "aniwaffle"},
        "text": "こんにちは", "voiceId": "voice-01", "language": "ja", "rate": 1.25,
    }))
    .unwrap()
}

#[test]
fn credentials_are_pinned_to_the_preset_even_for_imported_settings() {
    let mut connection = request().connection;
    for url in [
        "https://aniwaffle.com.example.test/v1",
        "https://aniwaffle.com/v1?other",
        "https://user@aniwaffle.com/v1",
        "http://127.0.0.1:8765/v1",
        "http://aniwaffle.com/v1",
    ] {
        connection.url = Some(url.into());
        assert!(matches!(
            Aniwaffle::new(&connection, Some("awp_fixture")),
            Err(e) if e == ANIWAFFLE_ENDPOINT_ERROR
        ));
    }
    connection.url = Some("https://aniwaffle.com/v1/".into());
    let api = Aniwaffle::new(&connection, Some("awp_fixture")).unwrap();
    assert_eq!(api.base, "https://aniwaffle.com/v1");
}

#[tokio::test]
async fn model_discovery_uses_workspace_auth_and_keeps_the_server_order() {
    let (base, server) = serve(vec![Response::json(
        "200 OK",
        json!({"models": [
            {"id": "waffle:0.1-flash-preview", "name": "Waffle Mono 0.1 Flash Preview", "channels": 1},
            {"id": "waffle:0.1-preview", "name": "Waffle Mono 0.1 Preview", "realtime": true},
            {"id": "waffle:0.1-stereo-preview", "name": "Waffle Stereo 0.1 Preview", "channels": 2},
            {"id": "waffle:future", "name": "New model", "capabilities": ["tts"]},
            {"id": "waffle:future", "name": "Duplicate"},
            {"id": "voice-01", "name": "Not a Waffle model"},
            {"id": "waffle:", "name": "Empty ID"},
            {"id": "waffle:blank", "name": "  "},
        ]}),
    )])
    .await;
    let connection = request().connection;
    let base = format!("{base}/v1");
    let mut api = Aniwaffle::new(&connection, Some("awp_fixture")).unwrap();
    api.base = &base;
    let models = api.models().await.unwrap();
    assert_eq!(
        models
            .iter()
            .map(|model| model.id.as_str())
            .collect::<Vec<_>>(),
        [
            "waffle:0.1-flash-preview",
            "waffle:0.1-preview",
            "waffle:0.1-stereo-preview",
            "waffle:future"
        ]
    );
    assert_eq!(models[3].name, "New model");
    let requests = server.await.unwrap();
    assert!(requests[0].head.starts_with("GET /v1/models "));
    assert!(requests[0].body.is_empty());
    assert!(
        requests[0]
            .head
            .to_ascii_lowercase()
            .contains("authorization: bearer awp_fixture")
    );
}

#[tokio::test]
async fn model_discovery_rejects_redirects_wrong_schema_and_server_details() {
    let (base, server) = serve(vec![
        Response::redirect("302 Found", "/redirected"),
        Response::json("200 OK", json!({"voices": [{"id": "voice-01"}]})),
        Response::json("401 Unauthorized", json!({"message": "awp_fixture"})),
        Response::json("402 Payment Required", json!({})),
    ])
    .await;
    let base = format!("{base}/v1");
    let mut api = Aniwaffle::new(&request().connection, Some("awp_fixture")).unwrap();
    api.base = &base;
    assert!(api.models().await.unwrap_err().contains("302"));
    assert!(api.models().await.is_err());
    let error = api.models().await.unwrap_err();
    assert!(error.contains("401"));
    assert!(!error.contains("awp_fixture"));
    assert_eq!(api.models().await.unwrap_err(), ANIWAFFLE_CREDIT_ERROR);
    assert!(
        server
            .await
            .unwrap()
            .iter()
            .all(|request| request.head.starts_with("GET /v1/models "))
    );
}

#[tokio::test]
async fn voices_and_saved_model_use_workspace_auth_and_local_rate() {
    let audio = b"RIFF\x24\0\0\0WAVE";
    let wav = || Response {
        status: "200 OK",
        content_type: "audio/wav",
        extra_headers: String::new(),
        body: audio.to_vec(),
    };
    let (base, server) = serve(vec![
        Response::json(
            "200 OK",
            json!({"voices": [
                {"id": "voice-01", "name": "Voice One", "capabilities": ["tts", "voice_tags"]}
            ]}),
        ),
        wav(),
        wav(),
    ])
    .await;
    let mut req = request();
    let base = format!("{base}/v1");
    let mut api = Aniwaffle::new(&req.connection, Some("awp_fixture")).unwrap();
    api.base = &base;
    let voices = api.voices().await.unwrap();
    assert_eq!(voices[0].id, "voice-01");
    assert_eq!(voices[0].label, "Voice One");
    let (wave, rate) = api.synthesize(&req).await.unwrap();
    assert_eq!(wave, audio);
    assert_eq!(rate, req.rate);
    req.connection.model = Some("waffle:0.1-stereo-preview".into());
    api.synthesize(&req).await.unwrap();
    let requests = server.await.unwrap();
    assert!(requests[0].head.starts_with("GET /v1/voices "));
    for r in &requests {
        assert!(
            r.head
                .to_ascii_lowercase()
                .contains("authorization: bearer awp_fixture")
        );
    }
    for r in &requests[1..] {
        assert!(r.head.starts_with("POST /v1/audio/speech "));
        let body: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(body["voice"], "voice-01");
        assert_eq!(body["input"], req.text);
        assert_eq!(body["response_format"], "wav");
        assert!(body.get("speed").is_none());
    }
    let default: Value = serde_json::from_slice(&requests[1].body).unwrap();
    assert!(default.get("model").is_none());
    let selected: Value = serde_json::from_slice(&requests[2].body).unwrap();
    assert_eq!(selected["model"], "waffle:0.1-stereo-preview");
}

#[tokio::test]
async fn limits_do_not_truncate_or_automatically_repeat_synthesis() {
    let (base, server) = serve(vec![
        Response::json(
            "402 Payment Required",
            json!({"code":"insufficient_credit","retryable":false}),
        ),
        Response::json(
            "402 Payment Required",
            json!({"message":"do not display server details"}),
        ),
    ])
    .await;
    let mut req = request();
    let base = format!("{base}/v1");
    let mut api = Aniwaffle::new(&req.connection, Some("awp_fixture")).unwrap();
    api.base = &base;
    req.text = "あ".repeat(20_001);
    assert_eq!(
        api.synthesize(&req).await.unwrap_err(),
        ANIWAFFLE_LENGTH_ERROR
    );
    req.text = "あ".repeat(501);
    req.connection.model = Some("  ".into());
    assert_eq!(
        api.synthesize(&req).await.unwrap_err(),
        ANIWAFFLE_CREDIT_ERROR
    );
    assert!(matches!(api.voices().await, Err(e) if e == ANIWAFFLE_CREDIT_ERROR));
    let requests = server.await.unwrap();
    assert!(requests[1].head.starts_with("GET /v1/voices "));
    assert!(requests[0].head.starts_with("POST /v1/audio/speech "));
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(body["input"], req.text);
    assert!(body.get("model").is_none());
}
