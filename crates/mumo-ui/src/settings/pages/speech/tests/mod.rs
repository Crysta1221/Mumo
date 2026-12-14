use super::*;

fn voice(id: &str, lang: &str) -> Voice {
    Voice {
        id: id.into(),
        label: id.into(),
        language: Some(lang.into()),
    }
}

#[test]
fn speech_distinguishes_os_voice_fetch_error_from_not_installed() {
    let failed = OsVoicesStatus::Failed;
    assert_eq!(
        classify_os_voice_availability(&failed, &[], "ja"),
        VoiceAvailability::FetchFailed
    );

    let loaded_only_en = OsVoicesStatus::Loaded(vec![voice("en-1", "en-US")]);
    assert_eq!(
        classify_os_voice_availability(&loaded_only_en, &[], "ja"),
        VoiceAvailability::NotInstalled
    );
    assert_eq!(
        classify_os_voice_availability(&loaded_only_en, &[], "en"),
        VoiceAvailability::Available
    );

    let loading = OsVoicesStatus::Loading;
    assert_eq!(
        classify_os_voice_availability(&loading, &[], "ja"),
        VoiceAvailability::Loading
    );
    // Existing controller voices allow immediate OS voice audition while refreshing.
    let cached = vec![voice("ja-1", "ja-JP")];
    assert_eq!(
        classify_os_voice_availability(&loading, &cached, "ja"),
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
