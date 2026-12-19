use super::*;

fn voice(id: &str, lang: &str) -> Voice {
    Voice {
        id: id.into(),
        label: id.into(),
        language: Some(lang.into()),
    }
}

#[test]
fn speech_save_prefetches_models_without_assigning_languages_or_fetching_speakers() {
    let mut settings = SettingsFile::default();
    let conns = ["aniwaffle", "voicevox", "coeiroink"].map(|kind| {
        SavedTtsConnection::from_json(&serde_json::json!({
            "id":kind, "kind":kind, "name":kind
        }))
        .unwrap()
    });
    assert_eq!(
        catalog_targets(&settings, &conns, None),
        vec![(&conns[0], false)]
    );
    assert_eq!(
        catalog_targets(&settings, &conns, Some("aniwaffle")),
        vec![(&conns[0], false)]
    );
    for kind in ["voicevox", "coeiroink"] {
        assert!(catalog_targets(&settings, &conns, Some(kind)).is_empty());
    }
    assert!(load_routes(&settings).is_empty());
    settings.extra.insert(
        "ttsRoutes".into(),
        serde_json::json!({
            "ja": {"connectionId":"aniwaffle","model":"waffle:0.1-preview"}
        }),
    );
    assert_eq!(
        catalog_targets(&settings, &conns, Some("aniwaffle")),
        vec![(&conns[0], true)]
    );
}

#[test]
fn speech_auto_discovery_visits_only_visible_supported_connections_once() {
    let mut settings = SettingsFile::default();
    settings.extra.insert(
        "ttsRoutes".into(),
        serde_json::json!({
            "ja": {"connectionId":"active"},
            "en": {"connectionId":"active"},
            "ko": {"connectionId":"unsupported"},
            "fr": {"connectionId":"hidden"}
        }),
    );
    let connections = [
        ("active", "aniwaffle"),
        ("unsupported", "aniwaffle"),
        ("hidden", "speech_api"),
    ]
    .map(|(id, kind)| {
        SavedTtsConnection::from_json(&serde_json::json!({
            "id": id, "kind":kind, "name":id
        }))
        .unwrap()
    });
    assert_eq!(
        assigned_connections(&settings, &connections),
        vec![&connections[0]]
    );
    settings
        .extra
        .insert("ttsLanguages".into(), serde_json::json!(["fr"]));
    assert_eq!(
        assigned_connections(&settings, &connections),
        vec![&connections[0], &connections[2]]
    );
}

#[test]
fn speech_distinguishes_os_voice_fetch_error_from_not_installed() {
    let voices = vec![voice("en-1", "en-US")];
    let classify = |status, lang| {
        classify_os_voice_availability(status, !voices_for_lang(&voices, lang).is_empty())
    };
    assert_eq!(
        classify(OsVoicesStatus::Failed, "en"),
        VoiceAvailability::FetchFailed
    );
    assert_eq!(
        classify(OsVoicesStatus::Loaded, "ja"),
        VoiceAvailability::NotInstalled
    );
    assert_eq!(
        classify(OsVoicesStatus::Loaded, "en"),
        VoiceAvailability::Available
    );
    assert_eq!(
        classify(OsVoicesStatus::Loading, "ja"),
        VoiceAvailability::Loading
    );
    assert_eq!(
        classify(OsVoicesStatus::Loading, "en"),
        VoiceAvailability::Available
    );
}

#[test]
fn speech_distinguishes_remote_voice_fetch_error_from_not_installed() {
    assert_eq!(
        classify_connection_voice_availability(true, None, None, "ja"),
        VoiceAvailability::Loading
    );
    assert_eq!(
        classify_connection_voice_availability(false, Some("connection refused"), None, "ja"),
        VoiceAvailability::FetchFailed
    );
    let en_only = vec![voice("en-1", "en-US")];
    assert_eq!(
        classify_connection_voice_availability(false, None, Some(&en_only), "ja"),
        VoiceAvailability::NotInstalled
    );
    assert_eq!(
        classify_connection_voice_availability(false, None, Some(&en_only), "en"),
        VoiceAvailability::Available
    );
}
