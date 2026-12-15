use super::*;

#[test]
fn settings_search_uses_catalog_metadata_and_dynamic_language_choices() {
    for engine in tts_engines() {
        assert!(
            search(engine.kind.id()).iter().any(|hit| matches!(
                hit,
                SearchResult::Entry(entry) if entry.target == SearchTarget::SpeechEngines
            )),
            "missing search result for {}",
            engine.kind.id()
        );
    }
    assert!(search("Aniwaffle").iter().any(|hit| matches!(
        hit,
        SearchResult::Entry(entry) if entry.target == SearchTarget::SpeechEngines
    )));
    assert!(search("English").iter().any(|hit| matches!(
        hit,
        SearchResult::Item(item) if item.id == "uiLocale"
    )));
}

#[test]
fn settings_search_finds_providers_local_models_and_other_sections() {
    let gemini = search("Gemini");
    assert!(
            gemini
                .iter()
                .any(|hit| hit.section() == SettingsSection::Providers
                    && matches!(hit, SearchResult::Entry(entry) if entry.target == SearchTarget::Provider("gemini"))),
            "expected Gemini provider entry"
        );

    let chatgpt = search("ChatGPT");
    assert!(
            chatgpt
                .iter()
                .any(|hit| hit.section() == SettingsSection::Providers
                    && matches!(hit, SearchResult::Entry(entry) if entry.target == SearchTarget::Provider("chatgpt-oauth"))),
            "expected ChatGPT provider entry"
        );

    let quant = search("量子化");
    assert!(
        quant.iter().any(|hit| matches!(
            hit,
            SearchResult::Entry(entry)
                if entry.id == "provider-local-models"
                    && entry.target == SearchTarget::LocalModels
        )),
        "expected quantization query to route to local models"
    );

    let plamo = search("PLaMo");
    assert!(plamo.iter().any(|hit| matches!(
        hit,
        SearchResult::Entry(entry)
            if entry.id == "provider-local-models"
                && entry.target == SearchTarget::LocalModels
    )));

    let ollama = search("Ollama");
    assert!(
        ollama
            .iter()
            .any(|hit| hit.section() == SettingsSection::Providers)
    );

    let lmstudio = search("LM Studio");
    assert!(
        lmstudio
            .iter()
            .any(|hit| hit.section() == SettingsSection::Providers)
    );

    let speech = search("音声");
    assert!(
        speech
            .iter()
            .any(|hit| hit.section() == SettingsSection::Speech)
    );

    let shortcuts = search("ショートカット");
    assert!(
        shortcuts
            .iter()
            .any(|hit| hit.section() == SettingsSection::Shortcuts)
    );

    let snapshot = search("画面翻訳");
    assert!(
        snapshot
            .iter()
            .any(|hit| hit.section() == SettingsSection::Snapshot)
    );

    let tray = search("トレイ");
    assert!(tray.iter().any(|hit| matches!(
        hit,
        SearchResult::Item(item) if item.id == "minimizeToTray"
    )));
}
