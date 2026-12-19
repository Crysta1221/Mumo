use super::*;

#[test]
fn grouped_speech_choices_preserve_model_colons_and_do_not_leak_voices() {
    let mut waffle = SavedTtsConnection::from_json(&serde_json::json!({
        "id":"aw", "kind":"aniwaffle", "name":"Aniwaffle"
    }))
    .unwrap();
    waffle.models = ["waffle:first", "waffle:future"]
        .map(|id| mumo_core::tts::TtsModel {
            id: id.into(),
            name: id.into(),
        })
        .into();
    let manual = SavedTtsConnection::from_json(&serde_json::json!({
        "id":"local", "kind":"speech_api", "name":"Local", "model":"irodori-tts"
    }))
    .unwrap();
    let conns = [waffle.clone(), manual.clone()];
    let items = engine_items(&conns, "ja");
    assert_eq!(items.len(), 5);
    assert_eq!(items[1].id, "local");
    assert!(items[1].group.is_none());
    assert_eq!(items[2].id, "aw");
    assert!(
        items[2..]
            .iter()
            .all(|item| item.group.as_deref() == Some("Aniwaffle") && item.leading.is_none())
    );
    assert!(
        items[3..]
            .iter()
            .all(|item| item.id.starts_with("aw:waffle:"))
    );
    assert_eq!(engine_items(&conns, "ko").len(), 2);

    let (_, model_id) = items[3].id.split_once(':').unwrap();
    let saved = SavedTtsRoute::from_json(&serde_json::json!({
        "connectionId":"aw", "model":"waffle:0.1-preview", "voiceId":"v1", "voiceLabel":"A"
    }))
    .unwrap();
    let updated = selected_route(&waffle, Some(model_id), Some(&saved)).unwrap();
    assert_eq!(updated.model.as_deref(), Some(model_id));
    assert_eq!(updated.voice_id, saved.voice_id);
    assert_eq!(updated.voice_label, saved.voice_label);
    let switched = selected_route(&manual, None, Some(&updated)).unwrap();
    assert_eq!(switched.connection_id, "local");
    assert!(
        switched.voice_id.is_none() && switched.voice_label.is_none() && switched.model.is_none()
    );
    assert!(selected_route(&waffle, Some("unlisted"), Some(&updated)).is_none());
    assert!(selected_route(&manual, Some(model_id), Some(&updated)).is_none());

    let default = selected_route(&waffle, None, Some(&updated)).unwrap();
    assert!(default.model.is_none());
    assert_eq!(default.voice_id, updated.voice_id);
    waffle.model = Some("waffle:legacy".into());
    let configured = engine_items(std::slice::from_ref(&waffle), "ja");
    assert!(!configured.iter().any(|item| item.id == "aw"));
    assert!(selected_route(&waffle, None, Some(&updated)).is_none());
    waffle.models.clear();
    let unchanged = selected_route(&waffle, None, Some(&updated)).unwrap();
    assert_eq!(unchanged, updated);
}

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
        name: "VOICEVOX",
        kind: Engine::Voicevox,
        url: Some("http://127.0.0.1:50021"),
        model: None,
    };
    assert!(preset_added(&preset, std::slice::from_ref(&conn)));
    preset.url = Some("http://127.0.0.1:50121");
    assert!(!preset_added(&preset, &[conn]));
}

#[test]
fn speech_legacy_compatible_connections_do_not_hide_other_presets() {
    let mut conn = SavedTtsConnection::from_json(&serde_json::json!({
        "id":"a","name":"Custom","kind":"speech_api","url":"https://one.example/v1/","model":"voice-a"
    })).unwrap();
    let a = SpeechPreset {
        name: "First",
        kind: Engine::SpeechApi,
        url: Some("https://one.example/v1"),
        model: Some("voice-a"),
    };
    let mut b = SpeechPreset {
        name: "Second",
        url: Some("https://two.example/v1"),
        ..a
    };
    assert!(preset_added(&a, std::slice::from_ref(&conn)));
    assert!(!preset_added(&b, std::slice::from_ref(&conn)));
    b.url = a.url;
    b.model = Some("voice-b");
    assert!(!preset_added(&b, std::slice::from_ref(&conn)));
    conn.url = Some("https://custom.example/v1".into());
    assert!(!preset_added(&a, &[conn]));
}

#[test]
fn speech_engines_without_models_remain_individual_choices() {
    let conns = [("voicevox", "VOICEVOX"), ("coeiroink", "COEIROINK")].map(|(id, name)| {
        SavedTtsConnection::from_json(&serde_json::json!({
            "id":id,"kind":id,"name":name
        }))
        .unwrap()
    });
    let items = engine_items(&conns, "ja");
    assert_eq!(items.len(), 3);
    for (item, conn) in items[1..].iter().zip(conns) {
        assert_eq!(item.id, conn.id);
        assert_eq!(item.label, conn.name);
        assert!(item.group.is_none());
    }
}

#[test]
fn renamed_preset_stays_hidden_after_reload() {
    let preset = SpeechPreset {
        name: "OpenAI",
        kind: Engine::SpeechApi,
        url: Some("https://api.openai.com/v1"),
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
