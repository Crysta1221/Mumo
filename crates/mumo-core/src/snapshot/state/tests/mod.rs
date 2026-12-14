use super::*;

fn dummy_target(model: &str) -> ProviderTarget {
    serde_json::from_value(serde_json::json!({
        "providerId": "p1",
        "kind": "openai",
        "baseUrl": "https://api.openai.com/v1",
        "model": model,
        "authMode": "bearer",
        "translationOnly": false
    }))
    .unwrap()
}

#[test]
fn translation_cache_evicts_oldest_above_limit() {
    let mut cache = TranslationCache::with_limit(MAX_CACHE_ENTRIES);
    let target = dummy_target("gpt-5-mini");
    for i in 0..(MAX_CACHE_ENTRIES + 10) {
        let key =
            TranslationCacheKey::new(&target, Some("en"), "ja", None, &[], &format!("line-{i}"));
        cache.insert(key, format!("訳-{i}"));
    }
    assert_eq!(cache.len(), MAX_CACHE_ENTRIES);
    let evicted = TranslationCacheKey::new(&target, Some("en"), "ja", None, &[], "line-0");
    let kept = TranslationCacheKey::new(&target, Some("en"), "ja", None, &[], "line-10");
    assert!(cache.get(&evicted).is_none());
    assert_eq!(cache.get(&kept), Some("訳-10"));
}

#[test]
fn ipc_structs_serialize_with_exact_camel_case_and_ref_key() {
    let model = SnapshotModelOption {
        ref_id: "p1:gpt-5-mini".into(),
        name: "GPT-5 Mini".into(),
        provider_id: "p1".into(),
        provider_name: "OpenAI".into(),
        kind: "openai".into(),
        translation_only: false,
    };
    let state = SnapshotHudState {
        selecting: false,
        has_region: true,
        translating: false,
        peeking: true,
        has_translation: true,
        translated_text: "こんにちは".into(),
        active_model_ref: Some("p1:gpt-5-mini".into()),
        available_models: vec![model],
        source_lang_name: "英語".into(),
        target_lang_name: "日本語".into(),
        capture_hotkey: "Ctrl+Alt+T".into(),
        peek_hotkey: "Ctrl+Alt+Space".into(),
        error: None,
    };
    let json = serde_json::to_value(&state).unwrap();
    assert_eq!(json["selecting"], false);
    assert_eq!(json["hasRegion"], true);
    assert_eq!(json["translating"], false);
    assert_eq!(json["peeking"], true);
    assert_eq!(json["hasTranslation"], true);
    assert_eq!(json["translatedText"], "こんにちは");
    assert_eq!(json["activeModelRef"], "p1:gpt-5-mini");
    assert_eq!(json["sourceLangName"], "英語");
    assert_eq!(json["targetLangName"], "日本語");
    assert_eq!(json["captureHotkey"], "Ctrl+Alt+T");
    assert_eq!(json["peekHotkey"], "Ctrl+Alt+Space");
    assert_eq!(json["availableModels"][0]["ref"], "p1:gpt-5-mini");
    assert_eq!(json["availableModels"][0]["providerId"], "p1");
    assert_eq!(json["availableModels"][0]["providerName"], "OpenAI");
    assert_eq!(json["availableModels"][0]["translationOnly"], false);
}

#[test]
fn snapshot_sync_config_deserializes_targets_by_ref_and_lang_codes() {
    let payload = serde_json::json!({
        "enabled": true,
        "target": {
            "providerId": "p1",
            "kind": "openai",
            "baseUrl": "https://api.openai.com/v1",
            "model": "gpt-5-mini",
            "authMode": "bearer",
            "translationOnly": false
        },
        "targetsByRef": {
            "p1:gpt-5-mini": {
                "providerId": "p1",
                "kind": "openai",
                "baseUrl": "https://api.openai.com/v1",
                "model": "gpt-5-mini",
                "authMode": "bearer",
                "translationOnly": false
            }
        },
        "activeModelRef": "p1:gpt-5-mini",
        "availableModels": [],
        "sourceLangName": "英語",
        "sourceLang": "English",
        "sourceLangCode": "en",
        "targetLangName": "中国語（簡体字）",
        "targetLang": "Chinese Simplified",
        "targetLangCode": "zh-CN",
        "styleInstruction": null,
        "glossary": [],
        "captureHotkey": "Ctrl+Alt+T",
        "peekHotkey": "Ctrl+Alt+Space",
        "theme": {
            "mode": "system",
            "resolvedDark": false,
            "themeId": "space",
            "cssVars": {}
        }
    });
    let config: SnapshotSyncConfig = serde_json::from_value(payload).unwrap();
    assert_eq!(config.source_lang_name, "英語");
    assert_eq!(config.target_lang_name, "中国語（簡体字）");
    assert_eq!(config.source_lang_code.as_deref(), Some("en"));
    assert_eq!(config.target_lang_code, "zh-CN");
    assert!(config.targets_by_ref.contains_key("p1:gpt-5-mini"));
}
