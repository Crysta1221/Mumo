use super::*;

#[test]
fn names_match_what_the_frontend_sends() {
    for engine in ALL {
        let parsed: Engine = serde_json::from_str(&format!("\"{}\"", engine.as_str())).unwrap();
        assert_eq!(parsed, engine);
    }
    assert!(serde_json::from_str::<Engine>("\"nope\"").is_err());
}

#[test]
fn only_http_engines_are_offered_with_presets() {
    let infos = all_info();
    let mut kinds: Vec<_> = infos.iter().map(|info| info.kind.as_str()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    assert_eq!(kinds.len(), infos.len());
    assert_eq!(
        kinds,
        ["aniwaffle", "coeiroink", "gemini", "speech_api", "voicevox"]
    );
    assert!(
        infos
            .iter()
            .flat_map(|info| &info.presets)
            .any(|preset| preset.model == Some("irodori-tts"))
    );
    assert!(
        infos
            .iter()
            .all(|info| !info.presets.is_empty() && !info.label.is_empty())
    );
}

#[test]
fn aniwaffle_lists_voices_without_an_editable_host() {
    let value = serde_json::to_value(Engine::Aniwaffle.info()).unwrap();
    assert_eq!(value["kind"], "aniwaffle");
    assert_eq!(value["group"], "api");
    assert_eq!(value["voice"], "list");
    assert_eq!(value["manualVoiceFallback"], true);
    assert_eq!(value["modelChoice"], "optional");
    assert_eq!(value["apiKey"]["required"], true);
    assert_eq!(value["presets"][0]["url"], "https://aniwaffle.com/v1");
    assert!(value["presets"][0].get("model").is_none());
    assert!(value.get("address").is_none());
    let legacy = serde_json::to_value(Engine::SpeechApi.info()).unwrap();
    assert_eq!(legacy["modelChoice"], "manual");
    assert_eq!(legacy["voice"], "manual");
    assert_eq!(legacy["apiKey"]["required"], false);
    assert_eq!(legacy["address"], "http");
}

#[test]
fn what_the_frontend_reads_keeps_its_shape() {
    let value = serde_json::to_value(Engine::Gemini.info()).unwrap();
    assert_eq!(value["kind"], "gemini");
    assert_eq!(value["group"], "api");
    assert_eq!(value["voice"], "list");
    assert_eq!(value["apiKey"]["required"], true);
    assert_eq!(value["presets"][0]["model"], "gemini-3.8-flash-tts");
    assert!(value.get("address").is_none());
    let coeiroink = serde_json::to_value(Engine::Coeiroink.info()).unwrap();
    assert_eq!(coeiroink["address"], "local-http");
}
