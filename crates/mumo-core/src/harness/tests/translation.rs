use super::*;

#[tokio::test]
async fn notes_follow_the_interface_while_the_translation_keeps_its_target() {
    for (locale, language, target, target_name, code) in [
        ("ja", "Japanese", "English", "英語", "en"),
        ("en", "English", "Japanese", "日本語", "ja"),
    ] {
        let (base, server) =
            serve(vec![completion(r#"{"translation":"result","notes":[]}"#)]).await;
        let root = tempfile::tempdir().unwrap();
        let mut turn = input(&base, "translate", "十人十色");
        turn.explanation_language = crate::harness::types::ExplanationLanguage::from_locale(locale);
        let cfg = &mut turn.mode_targets.translate;
        cfg.show_notes = true;
        cfg.target_lang = target_name.into();
        cfg.target_lang_eng = target.into();
        cfg.target_lang_code = code.into();
        byok_run_turn(&paths(root.path()), turn, unbounded_channel().0)
            .await
            .unwrap();
        let requests = server.await.unwrap();
        let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
        let prompt = body["messages"][0]["content"].as_str().unwrap();
        assert!(prompt.contains(&format!("into {target}")));
        assert!(prompt.contains(&format!("`notes[].text` in {language}")));
        assert!(prompt.contains(&format!("{language} explanation starting")));
        assert!(!prompt.contains("{language}"));
    }
}

#[tokio::test]
async fn translate_retries_then_preserves_the_detected_language_and_source() {
    let (base, server) = serve(vec![
        Response {
            status: "429 Too Many Requests",
            content_type: "application/json",
            extra_headers: String::new(),
            body: b"{}".to_vec(),
        },
        stream(&[
            "LANG:",
            " English\n",
            "プロジェクト {name} は準備完了です。",
        ]),
    ])
    .await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let text = "The project {name} is ready.";
    let failed = byok_run_turn(
        &paths,
        input(&base, "translate", text),
        unbounded_channel().0,
    )
    .await;
    assert!(failed.is_err());
    let result = byok_run_turn(
        &paths,
        input(&base, "translate", text),
        unbounded_channel().0,
    )
    .await
    .unwrap();
    let reply = serde_json::to_value(result.reply).unwrap();
    assert_eq!(reply["type"], "translation");
    assert_eq!(reply["translationOnly"], false);
    assert_eq!(reply["detectedLanguage"], "英語");
    assert_eq!(reply["sourceText"], text);
    assert_eq!(reply["text"], "プロジェクト {name} は準備完了です。");
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2);
    assert!(String::from_utf8_lossy(&requests[1].body).contains("<GLOSSARY>"));
}

#[tokio::test]
async fn document_passage_retry_explains_how_to_translate_an_unchanged_heading() {
    let (base, server) = serve(vec![stream(&["LANG: English\n", "典型的なプロセスデータ"])]).await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut turn = input(&base, "translate", "TYPICAL PROCESS DATA");
    turn.document_passage_retry = true;

    let result = byok_run_turn(&paths, turn, unbounded_channel().0)
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(result.reply).unwrap()["text"],
        "典型的なプロセスデータ"
    );
    let requests = server.await.unwrap();
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    let system = body["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("short headings"));
    assert!(system.contains("Preserve names, product identifiers, measurements, and units"));
    let user = body["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains("TYPICAL PROCESS DATA"));
}

#[tokio::test]
async fn document_editor_can_retranslate_and_request_a_distinct_alternative() {
    let (base, server) = serve(vec![
        stream(&["LANG: English\n", "プロジェクトの要約"]),
        completion("プロジェクト概要"),
    ])
    .await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let turn = input(&base, "translate", "");
    let pages = serde_json::from_value::<Vec<crate::document::DocumentPage>>(json!([{
        "blocks": [
            {"source": "Report heading", "translation": "報告書",
             "x": 0, "y": 0, "width": 220, "height": 25, "size": 18},
            {"source": "Project summary", "translation": "プロジェクトのまとめ",
             "x": 0, "y": 30, "width": 220, "height": 25, "size": 18}
        ]
    }]))
    .unwrap();

    let first = crate::document::translate_passage(&paths, turn.clone(), &pages, 0, 1, false)
        .await
        .unwrap();
    let alternative = crate::document::translate_passage(&paths, turn, &pages, 0, 1, true)
        .await
        .unwrap();
    assert_eq!(first, "プロジェクトの要約");
    assert_eq!(alternative, "プロジェクト概要");
    let requests = server.await.unwrap();
    let body: Value = serde_json::from_slice(&requests[1].body).unwrap();
    let prompt: Value =
        serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(prompt["Source"], "Project summary");
    assert_eq!(prompt["Current translation"], "プロジェクトのまとめ");
    assert_eq!(prompt["Reference context"], "Report heading");
}

#[tokio::test]
async fn plamo_uses_ollama_translation_template_even_with_notes_enabled() {
    let (base, server) = serve(vec![Response {
        status: "200 OK",
        content_type: "application/x-ndjson",
        extra_headers: String::new(),
        body: b"{\"message\":{\"content\":\"This is a test.\"},\"done\":false}\n{\"done\":true}\n"
            .to_vec(),
    }])
    .await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let source = "これはテストです。";
    let mut turn = input(&base, "translate", source);
    turn.known_languages.push(LanguageSpecInput {
        name: "日本語".into(),
        english: "Japanese".into(),
        code: "ja".into(),
    });
    let translate = &mut turn.mode_targets.translate;
    translate.show_notes = true;
    translate.style_name = "丁寧".to_string();
    translate.target_lang = "英語".to_string();
    translate.target_lang_code = "en".to_string();
    translate.target_lang_eng = "English".to_string();
    translate.provider = Some(
        serde_json::from_value(json!({
            "providerId": "plamo",
            "kind": "ollama",
            "baseUrl": base,
            "authMode": "none",
            "model": "mitmul/plamo-2-translate:Q4_0-ssm-f16",
            "translationOnly": true,
        }))
        .unwrap(),
    );

    let result = byok_run_turn(&paths, turn, unbounded_channel().0)
        .await
        .unwrap();
    let reply = serde_json::to_value(result.reply).unwrap();
    assert_eq!(reply["text"], "This is a test.");
    assert_eq!(reply["translationOnly"], true);
    assert_eq!(reply["detectedLanguage"], "日本語");
    assert_eq!(reply["source"], "日本語");
    assert_eq!(reply["style"], "");
    let requests = server.await.unwrap();
    assert!(requests[0].head.starts_with("POST /api/chat HTTP/1.1"));
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(
        body["messages"],
        json!([
            {"role": "system", "content": "English"},
            {"role": "user", "content": source},
        ])
    );
    assert_eq!(body["options"]["temperature"], 0.0);
}

#[tokio::test]
async fn translation_only_model_rejects_adjustment_without_instruction_text() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut turn = input("http://127.0.0.1:9", "translate", "");
    turn.mode_targets
        .translate
        .provider
        .as_mut()
        .unwrap()
        .translation_only = true;
    turn.quote =
        Some(serde_json::from_value(json!({"intent": "adjust", "text": "Hello"})).unwrap());
    let result = byok_run_turn(&paths, turn, unbounded_channel().0).await;
    assert!(result.unwrap_err().contains("調整できません"));
}

#[tokio::test]
async fn approved_translation_keeps_the_selected_model_if_the_route_is_invalid() {
    let (base, server) = serve(vec![
        completion(r#"{"decision":"ALLOW","mode":"unknown"}"#),
        completion(r#"{"translation":"準備完了です。","sourceLanguage":"English","notes":[{"term":"ready","text":"は準備完了と訳しました。"}]}"#),
    ]).await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut turn = input(&base, "translate", "Ready（準備済み）");
    turn.auto_mode = true;
    turn.mode_targets.translate.show_notes = true;
    turn.mode_targets.translate.provider.as_mut().unwrap().model = "selected-model".to_owned();
    assert!(matches!(
        route_by_rules(turn.current_mode, turn.auto_mode, &turn.text),
        Verdict::Ask
    ));

    let (tx, mut events) = unbounded_channel();
    let result = byok_run_turn(&paths, turn, tx).await.unwrap();
    assert!(
        events.try_recv().is_err(),
        "A translation with notes must not stream partial output"
    );
    let reply = serde_json::to_value(result.reply).unwrap();
    assert_eq!(reply["providerId"], "fixture");
    assert_eq!(reply["modelId"], "selected-model");
    assert_eq!(reply["text"], "準備完了です。");
    assert_eq!(reply["notes"][0]["term"], "ready");
    let calls = server.await.unwrap();
    assert_eq!(calls.len(), 2);
    for call in calls {
        let body: Value = serde_json::from_slice(&call.body).unwrap();
        assert_eq!(body["model"], "selected-model");
    }
}

#[tokio::test]
async fn leaves_source_text_in_translate_without_another_routing_call() {
    let (base, server) = serve(vec![
        completion(r#"{"decision":"SOURCE","mode":"talk"}"#),
        stream(&["LANG: Japanese\n", "Weather forecast."]),
    ])
    .await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut turn = input(&base, "translate", "天気予報");
    turn.auto_mode = true;
    let result = byok_run_turn(&paths, turn, unbounded_channel().0)
        .await
        .unwrap();
    assert_eq!(result.resolved_mode, ModeId::Translate);
    let reply = serde_json::to_value(result.reply).unwrap();
    assert_eq!(reply["text"], "Weather forecast.");
    let calls = server.await.unwrap();
    assert_eq!(calls.len(), 2);
    assert!(String::from_utf8_lossy(&calls[1].body).contains("<SOURCE_TEXT>"));
}

#[tokio::test]
async fn local_reverse_translation_keeps_only_the_translated_text() {
    let (base, server) = serve(vec![
        completion(r#"{"notes":[{"term":"準備完了","text":"は状態を端的に伝えます。"}]}"#),
        completion("<TARGET_TEXT>\nこれはテストです。\n</TARGET_TEXT>"),
    ])
    .await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let notes = byok_translation_notes(&paths, serde_json::from_value(json!({
        "provider": provider(&base), "detail": "標準", "sourceText": "The project is ready.",
        "translationText": "プロジェクトは準備完了です。", "sourceLangEng": "English",
        "targetLangEng": "Japanese", "styleName": "お任せ", "glossaryEnabled": false, "glossaryEntries": []
    })).unwrap()).await.unwrap();
    assert_eq!(notes[0].term, "準備完了");
    let back = byok_verify_back(&paths, serde_json::from_value(json!({
        "provider": provider(&base), "sourceText": "これはテストです。",
        "translationText": "This is a test.", "sourceLang": "自動判定",
        "sourceLangEng": "Auto-detect", "detectedLanguage": "日本語", "detectedLanguageEng": "Japanese"
    })).unwrap()).await.unwrap();
    assert_eq!(back.back, "これはテストです。");
    assert!(back.check.is_none());
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2);
    let request: serde_json::Value = serde_json::from_slice(&requests[1].body).unwrap();
    assert!(
        request["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Japanese (日本語)")
    );
    assert_eq!(request["messages"][1]["content"], "This is a test.");
}
