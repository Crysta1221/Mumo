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

fn cache_context(generation: u64) -> Arc<TranslationCacheContext> {
    Arc::new(TranslationCacheContext::new(
        generation,
        Some("English"),
        Some("en"),
        "Japanese",
        "ja",
        None,
        &[],
    ))
}

#[test]
fn translation_cache_evicts_oldest_above_limit() {
    let mut cache = TranslationCache::with_limit(MAX_CACHE_ENTRIES);
    let context = cache_context(1);
    for i in 0..(MAX_CACHE_ENTRIES + 10) {
        let key = context.key(&format!("line-{i}"), None, None);
        cache.insert(key, format!("訳-{i}"));
    }
    assert_eq!(cache.len(), MAX_CACHE_ENTRIES);
    let evicted = context.key("line-0", None, None);
    let kept = context.key("line-10", None, None);
    assert!(cache.get(&evicted).is_none());
    assert_eq!(cache.get(&kept), Some("訳-10"));
}

#[test]
fn changing_an_unselected_connection_does_not_reuse_its_old_translation() {
    let mut state = SnapshotStateInner::default();
    let mut a = dummy_target("model-a");
    let b = dummy_target("model-b");
    let a_ref = "p1:model-a";
    let b_ref = "p1:model-b";
    let targets = |a: &ProviderTarget, b: &ProviderTarget| {
        HashMap::from([(a_ref.to_owned(), a.clone()), (b_ref.to_owned(), b.clone())])
    };

    assert!(state.sync_targets(Some(a.clone()), Some(a_ref.into()), targets(&a, &b)));
    let a_before = state.target.as_ref().unwrap().generation;
    state.cache.insert(
        cache_context(a_before).key("Save", None, None),
        "旧A".into(),
    );
    assert!(state.select_target(b_ref).unwrap());
    let b_before = state.target.as_ref().unwrap().generation;
    state
        .cache
        .insert(cache_context(b_before).key("Save", None, None), "B".into());

    a.base_url = "https://example.invalid/v1".into();
    assert!(!state.sync_targets(Some(b.clone()), Some(b_ref.into()), targets(&a, &b)));
    assert_eq!(state.target.as_ref().unwrap().generation, b_before);
    assert!(state.select_target(a_ref).unwrap());
    let a_after = state.target.as_ref().unwrap().generation;
    assert_ne!(a_after, a_before);
    assert!(
        state
            .cache
            .get(&cache_context(a_after).key("Save", None, None))
            .is_none()
    );

    assert!(state.select_target(b_ref).unwrap());
    let b_after = state.target.as_ref().unwrap().generation;
    assert_eq!(
        state
            .cache
            .get(&cache_context(b_after).key("Save", None, None)),
        Some("B")
    );
}

#[test]
fn languages_style_and_glossary_are_all_part_of_the_cache_context() {
    let term = GlossaryEntryInput {
        source: "Table".into(),
        target: "表".into(),
        note: None,
    };
    let make_key = |source_code, target_code, style, terms: &[GlossaryEntryInput]| {
        Arc::new(TranslationCacheContext::new(
            1,
            Some("English"),
            source_code,
            "Chinese",
            target_code,
            style,
            terms,
        ))
        .key("Table", Some(CaptureBlockRole::Label), Some(10))
    };
    let original = make_key(Some("en"), "zh", None, &[]);
    assert_ne!(original, make_key(None, "zh", None, &[]));
    assert_ne!(original, make_key(Some("en"), "zh-tw", None, &[]));
    assert_ne!(original, make_key(Some("en"), "zh", Some("Formal"), &[]));
    assert_ne!(original, make_key(Some("en"), "zh", None, &[term]));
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
