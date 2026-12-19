use super::*;

#[test]
fn names_match_what_the_frontend_sends() {
    for engine in std::iter::once(Engine::System).chain(EXTERNAL.iter().copied()) {
        assert_eq!(serde_json::to_value(engine).unwrap(), engine.id());
        let parsed: Engine = serde_json::from_str(&format!("\"{}\"", engine.id())).unwrap();
        assert_eq!(parsed, engine);
        assert_eq!(Engine::from_id(engine.id()), Some(engine));
    }
    assert!(serde_json::from_str::<Engine>("\"nope\"").is_err());
}

#[test]
fn only_http_engines_are_offered_with_presets() {
    let infos = all_info();
    let mut kinds: Vec<_> = infos.iter().map(|info| info.kind.id()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    assert_eq!(kinds.len(), infos.len());
    assert!(!infos.is_empty());
    assert!(!kinds.contains(&Engine::System.id()));
    assert!(
        infos
            .iter()
            .flat_map(|info| info.settings.presets)
            .any(|preset| preset.model == Some("irodori-tts"))
    );
    assert!(
        infos
            .iter()
            .all(|info| !info.settings.presets.is_empty() && !info.settings.label.is_empty())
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

#[test]
fn registered_presets_are_unique_and_every_external_engine_can_synthesize() {
    let mut names = std::collections::HashSet::new();
    for &engine in EXTERNAL {
        let spec = engine.spec();
        assert!(
            spec.synthesize.is_some(),
            "missing adapter: {}",
            engine.id()
        );
        let mut preset_ids = std::collections::HashSet::new();
        for preset in spec.settings.presets {
            assert!(
                names.insert(preset.name),
                "duplicate preset: {}",
                preset.name
            );
            assert!(preset_ids.insert(preset.url.unwrap_or(engine.id())));
        }
    }
}

#[test]
fn credentials_are_requested_only_for_authenticated_remote_catalogs() {
    for (engine, voices, models) in [
        (Engine::Voicevox, false, false),
        (Engine::SpeechApi, true, false),
        (Engine::Aniwaffle, true, true),
        (Engine::Gemini, false, false),
    ] {
        let spec = engine.spec();
        assert_eq!(spec.voices_use_key(), voices);
        assert_eq!(spec.models_use_key(), models);
    }
}
