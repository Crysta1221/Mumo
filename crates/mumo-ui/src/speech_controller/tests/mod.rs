use super::*;

#[test]
fn os_voice_never_falls_back_to_a_different_language() {
    let voices = ["en-US", "ja-JP", "zh-CN"].map(|id| Voice {
        id: id.into(),
        label: id.into(),
        language: Some(id.into()),
    });
    assert_eq!(pick_os_voice(&voices, "ko", None), None);
    assert_eq!(pick_os_voice(&voices, "zh-Hant", Some("zh-CN")), None);
    assert_eq!(
        pick_os_voice(&voices, "ja", Some("en-US")).as_deref(),
        Some("ja-JP")
    );
    assert_eq!(
        pick_os_voice(&voices, "en", Some("removed")).as_deref(),
        Some("en-US")
    );
}

#[test]
fn retired_connections_round_trip_without_becoming_playable() {
    let data = json!({
        "id": "legacy", "name": "Custom", "kind": "voicepeak",
        "executable": "legacy.exe"
    });
    let connection = SavedTtsConnection::from_json(&data).unwrap();
    assert_eq!(connection.to_json(), data);
    assert!(connection.into_connection().is_none());
}

#[test]
fn gemini_route_survives_rename_and_manual_connections_never_inherit_keys() {
    let linked = SavedTtsConnection::gemini_provider("p1", "Original");
    let renamed = SavedTtsConnection::gemini_provider("p1", "Renamed");
    assert_eq!(linked.id, renamed.id);
    assert_ne!(linked.name, renamed.name);
    assert_eq!(linked.gemini_provider_id.as_deref(), Some("p1"));
    assert_eq!(linked.into_connection().unwrap().kind, Engine::Gemini);
    let manual = SavedTtsConnection::from_json(&linked.to_json()).unwrap();
    assert_eq!(manual.gemini_provider_id, None);
}

#[test]
fn gemini_voices_are_available_before_fetching() {
    let linked = SavedTtsConnection::gemini_provider("p1", "Gemini");
    let mut manual = SavedTtsConnection::from_json(&linked.to_json()).unwrap();
    for conn in [&linked, &manual] {
        let voices = conn.built_in_voices().unwrap();
        assert!(voices.iter().any(|voice| voice.id == "Kore"));
    }
    manual.kind = "voicevox".into();
    assert!(manual.built_in_voices().is_none());
}

#[test]
fn gemini_catalog_respects_disabled_models_and_custom_endpoints() {
    let mut provider = ProviderFile::new(
        "p".into(),
        "Gemini".into(),
        "gemini".into(),
        "https://generativelanguage.googleapis.com/v1beta/".into(),
    );
    provider.extra.insert(
        "disabledModelIds".into(),
        json!([mumo_core::tts::DEFAULT_GEMINI_MODEL]),
    );
    let conn = SavedTtsConnection::from_provider("p", &provider).unwrap();
    assert!(
        conn.gemini_models
            .iter()
            .all(|(id, _)| id != mumo_core::tts::DEFAULT_GEMINI_MODEL)
    );
    provider.base_url = "https://example.com/v1beta".into();
    assert!(SavedTtsConnection::from_provider("p", &provider).is_none());
    provider.base_url.clear();
    provider.extra.insert(
        "disabledModelIds".into(),
        json!(mumo_core::byok::models::gemini_speech_models().collect::<Vec<_>>()),
    );
    assert!(SavedTtsConnection::from_provider("p", &provider).is_none());
}

#[test]
fn gemini_routes_keep_the_voice_and_resolve_enabled_speech_models() {
    let mut provider = ProviderFile::new(
        "p".into(),
        "Gemini".into(),
        "gemini".into(),
        "https://generativelanguage.googleapis.com".into(),
    );
    provider.models = vec![
        json!({"id":"gemini-3.8-flash-lite-tts", "name":"Lite"}),
        json!({"id":"gemini-3.8-flash-tts", "name":"Flash"}),
        json!({"id":"gemini-2.5-flash-preview-tts"}),
        json!({"id":"gemini-2.5-flash"}),
    ];
    provider.extra.insert(
        "disabledModelIds".into(),
        json!(["gemini-2.5-flash-preview-tts"]),
    );
    let conn = SavedTtsConnection::from_provider("p", &provider).unwrap();
    assert_eq!(conn.gemini_models.len(), 2);
    let mut route =
        SavedTtsRoute::from_json(&json!({"connectionId":conn.id, "voiceId":"Kore"})).unwrap();
    assert_eq!(
        conn.selected_model(&route),
        Some(mumo_core::tts::DEFAULT_GEMINI_MODEL)
    );
    route.model = Some("gemini-3.8-flash-lite-tts".into());
    let saved = SavedTtsRoute::from_json(&route.to_json()).unwrap();
    assert_eq!(saved, route);
    assert_eq!(
        conn.selected_model(&saved),
        Some("gemini-3.8-flash-lite-tts")
    );
}

#[test]
fn speech_catalog_ignores_old_credentials_and_keeps_last_list_on_error() {
    let prior = uuid::Uuid::new_v4();
    let current = uuid::Uuid::new_v4();
    let mut catalog = VoiceCatalog {
        pending: Some(current),
        ..Default::default()
    };
    assert!(!catalog.finish(prior, Ok(Vec::new())));
    assert_eq!(catalog.pending, Some(current));
    assert!(catalog.voices.is_none());
    assert!(catalog.finish(
        current,
        Ok(vec![Voice {
            id: "v1".into(),
            label: "Voice A".into(),
            language: None,
        }])
    ));
    catalog.pending = Some(prior);
    assert!(catalog.finish(prior, Err("offline".into())));
    assert_eq!(catalog.voices.unwrap()[0].id, "v1");
    assert_eq!(catalog.error.as_deref(), Some("offline"));
}

#[test]
fn aniwaffle_catalog_uses_optional_model_and_voice_ids_not_labels() {
    let engines = serde_json::to_value(tts_engines()).unwrap();
    let find = |id: &str| {
        let engine = engines
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["kind"] == id)
            .unwrap();
        SpeechEngineMeta::from_json(engine).unwrap()
    };
    let meta = find("aniwaffle");
    assert_eq!(meta.api_key_required, Some(true));
    assert_eq!(meta.model_choice, ModelChoice::Optional);
    assert!(meta.address.is_none());
    assert!(!meta.allows_voice_input(false, None));
    assert!(meta.allows_voice_input(true, None));
    assert!(meta.needs_voice_selection());
    for id in ["speech_api", "gemini"] {
        assert_eq!(find(id).model_choice, ModelChoice::Manual);
    }
    let mut conn = SavedTtsConnection::from_json(&json!({
        "id":"c","kind":"aniwaffle","name":"Custom","url":meta.presets[0].url
    }))
    .unwrap();
    assert!(conn.to_json().get("model").is_none());
    assert!(conn.into_connection().unwrap().model.is_none());
    conn.model = Some("selected".into());
    assert_eq!(
        SavedTtsConnection::from_json(&conn.to_json()).unwrap(),
        conn
    );
    let route = SavedTtsRoute::from_json(&json!({
        "connectionId":"c", "voiceId":"v1", "voiceLabel":"Voice A"
    }))
    .unwrap();
    assert_eq!(route.to_json()["voiceId"], "v1");
    assert_eq!(route.to_json()["voiceLabel"], "Voice A");
}
