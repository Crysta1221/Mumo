use super::*;
use crate::test_http::{Response, serve};

fn connection(kind: Engine, url: Option<&str>) -> Connection {
    Connection {
        id: "test".into(),
        name: "Test".into(),
        kind,
        url: url.map(str::to_owned),
        model: None,
    }
}

fn request(connection: Connection, voice_id: &str) -> Request {
    Request {
        gemini_provider_id: None,
        id: "test-job".into(),
        connection,
        voice_id: voice_id.into(),
        text: "こんにちは & {name}".into(),
        language: "ja".into(),
        rate: 1.2,
    }
}

#[tokio::test]
async fn voicevox_query_is_relayed_unchanged_and_preserves_its_path_prefix() {
    let query = json!({"speedScale": 1.0, "accent_phrases": [], "engineExtension": true});
    let audio = b"RIFF\x24\0\0\0WAVE";
    let (base, server) = serve(vec![
        Response {
            status: "200 OK",
            content_type: "application/json",
            extra_headers: String::new(),
            body: query.to_string().into_bytes(),
        },
        Response {
            status: "200 OK",
            content_type: "audio/wav",
            extra_headers: String::new(),
            body: audio.to_vec(),
        },
    ])
    .await;
    let connection = connection(Engine::Voicevox, Some(&format!("{base}/engine/")));
    let (wave, rate) = synthesize(&request(connection, "2"), None).await.unwrap();
    assert_eq!(wave, audio);
    assert_eq!(rate, 1.2);
    let requests = server.await.unwrap();
    assert!(
        requests[0]
            .head
            .starts_with("POST /engine/audio_query?speaker=2&text=")
    );
    assert!(requests[0].head.contains("%26"));
    assert!(
        requests[1]
            .head
            .starts_with("POST /engine/synthesis?speaker=2 ")
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&requests[1].body).unwrap(),
        query
    );
}

#[tokio::test]
async fn speech_api_lists_irodori_voices_and_passes_its_bearer_and_speed() {
    let (base, server) = serve(vec![
        Response {
            status: "200 OK",
            content_type: "application/json",
            extra_headers: String::new(),
            body: json!({"voices": [{"voice_id": "alice"}]})
                .to_string()
                .into_bytes(),
        },
        Response {
            status: "401 Unauthorized",
            content_type: "application/json",
            extra_headers: String::new(),
            body: b"{}".to_vec(),
        },
    ])
    .await;
    let mut connection = connection(Engine::SpeechApi, Some(&format!("{base}/v1")));
    connection.model = Some("irodori-tts".into());
    assert_eq!(
        list_voices(&connection, Some("test-key")).await.unwrap()[0].id,
        "alice"
    );
    let error = synthesize(&request(connection, "alice"), Some("test-key"))
        .await
        .unwrap_err();
    assert!(error.contains("401"));
    assert!(!error.contains("test-key"));
    let requests = server.await.unwrap();
    assert!(requests[0].head.starts_with("GET /v1/audio/voices "));
    assert!(requests[1].head.starts_with("POST /v1/audio/speech "));
    assert!(
        requests[1]
            .head
            .to_ascii_lowercase()
            .contains("authorization: bearer test-key")
    );
    let body: Value = serde_json::from_slice(&requests[1].body).unwrap();
    assert_eq!(body["model"], "irodori-tts");
    assert_eq!(body["voice"], "alice");
    assert_eq!(body["response_format"], "wav");
    assert!((body["speed"].as_f64().unwrap() - 1.2).abs() < 0.0001);
}

#[tokio::test]
async fn aniwaffle_requires_credentials_without_changing_speech_api_requirements() {
    let ani = connection(Engine::Aniwaffle, None);
    assert!(matches!(list_voices(&ani, None).await, Err(e) if e == ANIWAFFLE_KEY_ERROR));
    assert!(matches!(list_voices(&ani, Some("  ")).await, Err(e) if e == ANIWAFFLE_KEY_ERROR));
    assert_eq!(
        synthesize(&request(ani, "fixture"), None)
            .await
            .unwrap_err(),
        ANIWAFFLE_KEY_ERROR,
    );
    let legacy = connection(Engine::SpeechApi, None);
    assert_eq!(
        synthesize(&request(legacy, "fixture"), None)
            .await
            .unwrap_err(),
        "読み上げモデルを設定してください。",
    );
}

#[test]
fn keeps_https_prefix_and_limits_unencrypted_connections_to_loopback() {
    let remote = connection(Engine::SpeechApi, Some("https://example.test:8443/tts/v1/"));
    assert_eq!(
        endpoint(&remote, &["audio", "speech"]).unwrap().as_str(),
        "https://example.test:8443/tts/v1/audio/speech"
    );
    for url in [
        "http://192.168.1.2",
        "http://127.0.0.1.example.test",
        "https://user@example.test",
        "http://localhost?q=x",
    ] {
        assert!(endpoint(&connection(Engine::Voicevox, Some(url)), &["speakers"]).is_err());
    }
    assert!(
        endpoint(
            &connection(Engine::Voicevox, Some("http://[::1]:50021")),
            &["speakers"]
        )
        .is_ok()
    );
}

#[test]
fn uses_compound_coeiroink_ids_and_skips_singing_styles() {
    let speakers = serde_json::from_value(json!([{
        "speakerName": "Speaker", "speakerUuid": "speaker",
        "styles": [{"styleName": "Normal", "styleId": 0}, {"name": "Song", "id": 1, "type": "sing"}]
    }]))
    .unwrap();
    let voices = vox_voices(speakers, true);
    assert_eq!(voices.len(), 1);
    assert_eq!(voices[0].id, "speaker:0");
}

#[test]
fn gemini_request_uses_the_selected_model_voice_and_text_without_storage() {
    let mut req = request(connection(Engine::Gemini, None), "Kore");
    assert_eq!(
        gemini_request(&req)["model"],
        crate::tts::DEFAULT_GEMINI_MODEL
    );
    req.connection.model = Some("gemini-3.8-flash-lite-tts".into());
    let body = gemini_request(&req);
    assert_eq!(body["model"], "gemini-3.8-flash-lite-tts");
    assert_eq!(body["input"][0]["content"][0]["text"], req.text);
    assert_eq!(
        body["generation_config"]["speech_config"][0]["voice"],
        "Kore"
    );
    assert_eq!(body["response_format"]["mime_type"], "audio/wav");
    assert_eq!(body["store"], false);
}

#[test]
fn extracts_last_audio_block_from_gemini_model_output() {
    let payload = json!({"steps": [
        {"type": "user_input", "content": [{"type": "audio", "data": "wrong"}]},
        {"type": "model_output", "content": [{"type": "audio", "data": "YQ=="}, {"type": "audio", "data": "Yg=="}]},
    ]});
    assert_eq!(gemini_audio(&payload).unwrap(), b"b");
    assert!(gemini_audio(&json!({"steps": []})).is_err());
}
