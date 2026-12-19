use super::*;
use mumo_core::storage::ModelFlag;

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
    provider.set_model_flag(
        ModelFlag::Disabled,
        mumo_core::tts::DEFAULT_GEMINI_MODEL,
        true,
    );
    let conn = SavedTtsConnection::from_provider("p", &provider).unwrap();
    assert!(
        conn.models
            .iter()
            .all(|model| model.id != mumo_core::tts::DEFAULT_GEMINI_MODEL)
    );
    provider.base_url = "https://example.com/v1beta".into();
    assert!(SavedTtsConnection::from_provider("p", &provider).is_none());
    provider.base_url.clear();
    for model in mumo_core::byok::models::gemini_speech_models() {
        provider.set_model_flag(ModelFlag::Disabled, model, true);
    }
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
        json!({"id":"gemini-3.8-flash-lite-tts", "name":"Lite"}).into(),
        json!({"id":"gemini-3.8-flash-tts", "name":"Flash"}).into(),
        json!({"id":"gemini-2.5-flash-preview-tts"}).into(),
        json!({"id":"gemini-2.5-flash"}).into(),
    ];
    provider.set_model_flag(ModelFlag::Disabled, "gemini-2.5-flash-preview-tts", true);
    let conn = SavedTtsConnection::from_provider("p", &provider).unwrap();
    assert_eq!(conn.models.len(), 2);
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
    let mut connection = SavedTtsConnection::from_json(&json!({
        "id":"c","kind":"voicevox","name":"Voice","url":"http://localhost:50021"
    }))
    .unwrap();
    let mut catalog = SpeechCatalog::default();
    let prior = catalog.begin(&connection).unwrap();
    assert!(catalog.begin(&connection).is_none());
    connection.url = Some("http://localhost:50022".into());
    let current = catalog.begin(&connection).unwrap();
    assert!(!catalog.finish(prior, Ok(Vec::new())));
    assert_eq!(catalog.pending, Some(current));
    assert!(catalog.voices.is_none());
    assert!(catalog.finish(
        current,
        Ok(vec![Voice {
            id: "v1".into(),
            label: "Voice A".into(),
            language: None,
        }]),
    ));
    let retry = catalog.begin(&connection).unwrap();
    assert!(catalog.finish(retry, Err("offline".into())));
    assert_eq!(catalog.voices.unwrap()[0].id, "v1");
    assert_eq!(catalog.error.as_deref(), Some("offline"));
}

#[test]
fn speech_prefetch_and_first_selection_share_models_without_losing_voices() {
    let conn = SavedTtsConnection::from_json(&json!({
        "id":"aw","kind":"aniwaffle","name":"Aniwaffle"
    }))
    .unwrap();
    let mut catalog = SpeechCatalog::default();
    let models = catalog.begin_models(&conn).unwrap();
    assert!(catalog.pending.is_none());
    assert!(catalog.begin_models(&conn).is_none());
    let voices = catalog.begin(&conn).unwrap();
    assert!(catalog.finish(
        voices,
        Ok(vec![Voice {
            id: "v1".into(),
            label: "Voice".into(),
            language: None
        }])
    ));
    assert!(catalog.finish_models(
        models,
        Ok(vec![TtsModel {
            id: "waffle:future".into(),
            name: "Future".into(),
        }])
    ));
    assert_eq!(catalog.voices.as_ref().unwrap()[0].id, "v1");
    assert!(catalog.begin_models(&conn).is_none());
    assert!(!catalog.finish_models(models, Ok(Vec::new())));
    assert_eq!(catalog.models.unwrap()[0].id, "waffle:future");
}

#[test]
fn empty_discovery_results_are_not_retried_until_invalidated_but_errors_can_retry() {
    let conn = SavedTtsConnection::from_json(&json!({
        "id":"aw","kind":"aniwaffle","name":"Aniwaffle"
    }))
    .unwrap();
    let mut catalog = SpeechCatalog::default();
    let failed = catalog.begin_models(&conn).unwrap();
    assert!(catalog.finish_models(failed, Err("offline".into())));
    assert!(catalog.models.is_none());
    let retry = catalog.begin_models(&conn).unwrap();
    assert!(catalog.finish_models(retry, Ok(Vec::new())));
    assert_eq!(catalog.models.as_deref(), Some(&[][..]));
    assert!(catalog.begin_models(&conn).is_none());
}

#[test]
fn speech_models_are_discovered_without_rewriting_legacy_defaults_or_voice_ids() {
    let original = json!({"id":"aw","kind":"aniwaffle","name":"Aniwaffle"});
    let mut conn = SavedTtsConnection::from_json(&original).unwrap();
    conn.populate_models(&[]);
    assert!(conn.models.is_empty());
    assert!(Engine::Aniwaffle.known_models().is_empty());
    let mut route = SavedTtsRoute::from_json(&json!({
        "connectionId":"aw","voiceId":"v1","voiceLabel":"Voice A"
    }))
    .unwrap();
    assert!(conn.for_route(&route).unwrap().model.is_none());
    route.model = Some("waffle:future".into());
    assert_eq!(conn.for_route(&route).unwrap().model, route.model);
    let fetched = TtsModel {
        id: "waffle:future".into(),
        name: "Future".into(),
    };
    conn.populate_models(std::slice::from_ref(&fetched));
    assert_eq!(conn.models, vec![fetched]);
    assert_eq!(conn.for_route(&route).unwrap().model, route.model);
    assert_eq!(conn.to_json(), original);
    assert_eq!(
        SavedTtsRoute::from_json(&route.to_json()).as_ref(),
        Some(&route)
    );

    conn.model = Some("waffle:custom".into());
    let different = TtsModel {
        id: "waffle:replacement".into(),
        name: "Replacement".into(),
    };
    conn.populate_models(std::slice::from_ref(&different));
    assert_eq!(conn.models, vec![different]);
    assert_eq!(conn.for_route(&route).unwrap().model, route.model);
    conn.populate_models(&[]);
    assert!(conn.models.is_empty());
    assert_eq!(
        conn.for_route(&SavedTtsRoute::default()).unwrap().model,
        conn.model
    );
}

#[test]
fn speech_models_do_not_reenable_disabled_byok_or_override_manual_connections() {
    let mut linked = SavedTtsConnection::gemini_provider("p", "Gemini");
    linked.models = vec![TtsModel {
        id: "enabled".into(),
        name: "Enabled".into(),
    }];
    linked.model = Some("enabled".into());
    let route = SavedTtsRoute {
        model: Some("disabled".into()),
        ..Default::default()
    };
    assert_eq!(linked.for_route(&route).unwrap().model, linked.model);
    let mut manual = SavedTtsConnection::from_json(&json!({
        "id":"manual","kind":"speech_api","name":"Local","model":"irodori-tts"
    }))
    .unwrap();
    manual.populate_models(&[]);
    assert!(manual.models.is_empty());
    assert_eq!(manual.for_route(&route).unwrap().model, manual.model);
}

#[test]
fn aniwaffle_catalog_uses_optional_model_and_voice_ids_not_labels() {
    let engines = tts_engines();
    let find = |kind: Engine| {
        &engines
            .iter()
            .find(|engine| engine.kind == kind)
            .unwrap()
            .settings
    };
    let meta = find(Engine::Aniwaffle);
    assert!(meta.api_key.is_some_and(|key| key.required));
    assert_eq!(meta.model_choice, ModelChoice::Optional);
    assert!(meta.address.is_none());
    assert!(!allows_voice_input(meta, false, None));
    assert!(allows_voice_input(meta, true, None));
    for kind in [Engine::SpeechApi, Engine::Gemini] {
        assert_eq!(find(kind).model_choice, ModelChoice::Manual);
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

#[test]
fn system_voice_reload_is_single_flight_and_keeps_the_last_snapshot_while_pending() {
    let mut catalog = SystemVoices::default();
    assert!(catalog.begin());
    assert!(!catalog.begin());
    assert!(
        catalog
            .finish(Ok(vec![Voice {
                id: "cached".into(),
                label: "Cached".into(),
                language: Some("ja-JP".into()),
            }]))
            .is_none()
    );
    assert_eq!(catalog.status, OsVoicesStatus::Loaded);
    let previous = Arc::clone(&catalog.voices);
    assert!(catalog.begin());
    assert!(Arc::ptr_eq(&catalog.voices, &previous));
    assert_eq!(
        catalog.finish(Err("offline".into())).as_deref(),
        Some("offline")
    );
    assert_eq!(catalog.status, OsVoicesStatus::Failed);
    assert!(catalog.voices.is_empty());
    assert!(catalog.begin());
    assert!(catalog.finish(Ok(Vec::new())).is_none());
    assert_eq!(catalog.status, OsVoicesStatus::Loaded);
}

#[test]
fn replay_uses_distinct_valid_request_ids() {
    let service = Arc::new(Service::default());
    assert_ne!(request_id(1), request_id(2));
    for generation in [1, 2, u64::MAX] {
        tts_stop(&service, request_id(generation)).unwrap();
    }
}

#[test]
fn speech_errors_localize_validation_and_keep_diagnostics() {
    assert_eq!(
        speech_error_message("tts.id".into()),
        ui_text!("speech_controller.error.id")
    );
    assert!(speech_error_message("tts.auth:401".into()).contains("401"));
    assert_eq!(
        speech_error_message("device: disconnected".into()),
        "device: disconnected"
    );
}
