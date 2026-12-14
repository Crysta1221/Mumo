use super::*;

#[test]
fn aniwaffle_is_only_offered_for_japanese_and_english() {
    let conn = SavedTtsConnection::from_json(&serde_json::json!({
        "id":"aw", "kind":"aniwaffle", "name":"Aniwaffle"
    }))
    .unwrap();
    for code in ["ja", "en", "ja-JP", "EN-US"] {
        assert!(conn.supports_language(code));
    }
    for code in ["ko", "zh-CN", "fr", ""] {
        assert!(!conn.supports_language(code));
    }
}

#[test]
fn presets_match_the_connection_without_hiding_other_voicevox_servers() {
    let conn = SavedTtsConnection::from_json(&serde_json::json!({
        "id":"a", "kind":"voicevox", "name":"Custom", "url":"http://127.0.0.1:50021/"
    }))
    .unwrap();
    let mut preset = SpeechPreset {
        name: "VOICEVOX".into(),
        kind: "voicevox".into(),
        url: Some("http://127.0.0.1:50021".into()),
        model: None,
    };
    assert!(preset_added(&preset, std::slice::from_ref(&conn)));
    preset.url = Some("http://127.0.0.1:50121".into());
    assert!(!preset_added(&preset, &[conn]));
}

#[test]
fn renamed_preset_stays_hidden_after_reload() {
    let preset = SpeechPreset {
        name: "OpenAI".into(),
        kind: "speech_api".into(),
        url: Some("https://api.openai.com/v1".into()),
        model: None,
    };
    let mut conn = SavedTtsConnection::from_json(&serde_json::json!({
        "id":"x","name":"Custom","kind":"speech_api","url":"https://api.openai.com/v1/"
    }))
    .unwrap();
    assert!(preset_added(&preset, std::slice::from_ref(&conn)));
    conn.preset_id = Some(preset.id().into());
    conn.url = Some("https://example.com/v1".into());
    assert!(preset_added(
        &preset,
        &[SavedTtsConnection::from_json(&conn.to_json()).unwrap()]
    ));
}
