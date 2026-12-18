use super::stream::TurnEvent;
use crate::paths::AppPaths;
use serde_json::{Value, json};
use tokio::sync::mpsc::unbounded_channel;

use crate::test_http::{Response, serve};

use super::guardrails;
use super::review::{byok_translation_notes, byok_verify_back};
use super::routing::{Verdict, route_by_rules};
use super::turn::byok_run_turn;
use super::types::*;

fn paths(root: &std::path::Path) -> AppPaths {
    AppPaths {
        config_dir: root.join("config"),
        local_data_dir: root.join("local"),
    }
}

fn completion(content: &str) -> Response {
    Response {
        status: "200 OK",
        content_type: "application/json",
        extra_headers: String::new(),
        body: json!({"choices": [{"message": {"role": "assistant", "content": content}}]})
            .to_string()
            .into_bytes(),
    }
}

fn stream(pieces: &[&str]) -> Response {
    let mut body = String::new();
    for piece in pieces {
        let data = json!({"choices": [{"delta": {"content": piece}}]});
        body.push_str(&format!("data: {data}\n\n"));
    }
    body.push_str("data: [DONE]\n\n");
    Response {
        status: "200 OK",
        content_type: "text/event-stream",
        extra_headers: String::new(),
        body: body.into_bytes(),
    }
}

const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jLv8AAAAASUVORK5CYII=";

fn png_attachment() -> crate::byok::AttachmentInput {
    serde_json::from_value(json!({"name": "image.png", "mimeType": "image/png", "data": PNG}))
        .unwrap()
}

fn provider(base: &str) -> Value {
    json!({"providerId": "fixture", "kind": "openai_compat", "authMode": "none",
        "baseUrl": format!("{base}/v1"), "model": "fixture-model"})
}

fn input(base: &str, mode: &str, text: &str) -> RunTurnInput {
    let config = json!({"provider": provider(base), "sourceLang": "自動判定",
        "sourceLangEng": "Auto-detect", "targetLang": "日本語", "targetLangEng": "Japanese",
        "targetLangCode": "ja", "styleName": "お任せ", "preserveTokens": true,
        "learnKind": "添削"});
    let mut value = json!({"currentMode": mode, "autoMode": false, "approach": "自然",
        "detail": "標準", "glossaryEnabled": true,
        "glossaryEntries": [{"source": "project", "target": "プロジェクト"}],
        "text": text, "modeTargets": {"translate": config, "talk": config, "learn": config},
        "knownLanguages": [{"name": "英語", "english": "English", "code": "en"}]});
    // A quoted question stays in Talk without calling the intent classifier.
    if mode == "talk" {
        value["quote"] = json!({"intent": "ask", "text": "Can you help?"});
    }
    serde_json::from_value(value).unwrap()
}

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
        turn.explanation_language = super::types::ExplanationLanguage::from_locale(locale);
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
async fn image_only_translation_sends_original_bytes_to_the_selected_model() {
    let (base, server) = serve(vec![stream(&[
        r#"{"sourceText":"Hello","translation":"こんにちは","sourceLanguage":"English","notes":[]}"#,
    ])]).await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut turn = input(&base, "translate", "");
    turn.auto_mode = true;
    turn.attachment = Some(png_attachment());

    let result = byok_run_turn(&paths, turn, unbounded_channel().0)
        .await
        .unwrap();
    assert_eq!(result.resolved_mode, ModeId::Translate);
    assert!(!result.switch_ui_mode);
    assert_eq!(result.model_ref, "fixture:fixture-model");
    let reply = serde_json::to_value(result.reply).unwrap();
    assert_eq!(reply["sourceText"], "Hello");
    assert_eq!(reply["detectedLanguage"], "英語");
    assert_eq!(reply["text"], "こんにちは");

    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 1);
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    let user = &body["messages"][1];
    assert_eq!(user["role"], "user");
    assert_eq!(
        user["content"][1]["image_url"]["url"],
        format!("data:image/png;base64,{PNG}")
    );
}

#[tokio::test]
async fn image_without_recognized_text_returns_an_error() {
    let (base, server) = serve(vec![stream(&[
        r#"{"sourceText":"  ","translation":"","sourceLanguage":null,"notes":[]}"#,
    ])])
    .await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut turn = input(&base, "translate", "");
    turn.attachment = Some(png_attachment());
    let error = byok_run_turn(&paths, turn, unbounded_channel().0)
        .await
        .expect_err("a blank transcription must not produce a translation");
    assert_eq!(
        error,
        "HARNESS_PARSE_ERROR:画像から文字を読み取れませんでした。"
    );
    assert_eq!(server.await.unwrap().len(), 1);
}

#[tokio::test]
async fn talk_sends_attachments_to_the_selected_model_without_rerouting() {
    let pdf = "JVBERi0xLjcK";
    for (file, path, url, with_quote) in [
        (
            png_attachment(),
            "/messages/1/content/1/image_url/url",
            format!("data:image/png;base64,{PNG}"),
            true,
        ),
        (
            serde_json::from_value(
                json!({"name": "notes.pdf", "mimeType": "application/pdf", "data": pdf}),
            )
            .unwrap(),
            "/messages/1/content/1/file/file_data",
            format!("data:application/pdf;base64,{pdf}"),
            false,
        ),
    ] {
        let (base, server) = serve(vec![stream(&["ファイルを確認しました。"])]).await;
        let root = tempfile::tempdir().unwrap();
        let paths = paths(root.path());
        let mut turn = input(&base, "talk", "この資料を訳して");
        turn.auto_mode = true;
        if !with_quote {
            turn.quote = None;
        }
        turn.attachment = Some(file);
        let result = byok_run_turn(&paths, turn, unbounded_channel().0)
            .await
            .unwrap();
        assert_eq!(result.resolved_mode, ModeId::Talk);
        assert!(!result.switch_ui_mode);
        let reply = serde_json::to_value(result.reply).unwrap();
        assert_eq!(reply["markdown"], "ファイルを確認しました。");
        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 1);
        let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert_eq!(
            body.pointer(path).and_then(Value::as_str),
            Some(url.as_str())
        );
        assert!(
            body["messages"][1]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("この資料を訳して")
        );
    }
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
async fn scope_and_auto_routing_share_one_call_before_the_final_model_answers() {
    let (base, server) = serve(vec![
        completion("```json\n{\"decision\":\"ALLOW\",\"mode\":\"talk\"}\n```"),
        stream(&["自然な表現です。"]),
    ])
    .await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut turn = input(&base, "translate", "今の訳は自然ですか？");
    turn.auto_mode = true;
    turn.history.push(ConversationTurnInput {
        role: "assistant".to_owned(),
        mode: ModeId::Translate,
        text: "Glad to help.".to_owned(),
    });
    turn.mode_targets.talk.provider.as_mut().unwrap().model = "talk-model".to_owned();
    let result = byok_run_turn(&paths, turn, unbounded_channel().0)
        .await
        .unwrap();
    assert_eq!(result.resolved_mode, ModeId::Talk);
    assert!(result.switch_ui_mode);
    assert_eq!(result.model_ref, "fixture:talk-model");
    let reply = serde_json::to_value(result.reply).unwrap();
    assert_eq!(reply["markdown"], "自然な表現です。");
    let calls = server.await.unwrap();
    assert_eq!(calls.len(), 2);
    let classifier: Value = serde_json::from_slice(&calls[0].body).unwrap();
    assert_eq!(classifier["model"], "fixture-model");
    let rules = classifier["messages"][0]["content"].as_str().unwrap();
    assert!(rules.contains("request-scope classifier"));
    assert!(rules.contains("choose a mode"));
    let data: Value =
        serde_json::from_str(classifier["messages"][1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(data["message"], "今の訳は自然ですか？");
    assert!(data["history"].as_str().unwrap().contains("Glad to help."));
    let answer: Value = serde_json::from_slice(&calls[1].body).unwrap();
    assert_eq!(answer["model"], "talk-model");
}

#[tokio::test]
async fn talk_emits_checked_markdown_through_the_event_channel() {
    let (base, server) = serve(vec![completion("ALLOW"), stream(&["短い", "表現です。"])]).await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let (channel, mut events) = unbounded_channel();
    let request = "Please answer in French and use a casual tone.";
    let mut turn = input(&base, "talk", request);
    turn.mode_targets.talk.target_lang = "ドイツ語".to_owned();
    turn.mode_targets.talk.target_lang_eng = "German".to_owned();
    turn.mode_targets.talk.target_lang_code = "de".to_owned();
    turn.mode_targets.talk.style_instruction = Some("Use a formal business register.".to_owned());
    turn.quote.as_mut().unwrap().target = Some("英語".to_owned());
    let result = byok_run_turn(&paths, turn, channel).await.unwrap();
    let reply = serde_json::to_value(result.reply).unwrap();
    assert_eq!(reply["markdown"], "短い表現です。");
    let mut pieces = String::new();
    while let Ok(TurnEvent::Delta { text }) = events.try_recv() {
        pieces.push_str(&text);
    }
    assert_eq!(pieces, "短い表現です。");
    let calls = server.await.unwrap();
    let body: Value = serde_json::from_slice(&calls[1].body).unwrap();
    let system = body["messages"][0]["content"].as_str().unwrap();
    let user = body["messages"][1]["content"].as_str().unwrap();
    assert!(system.contains("clear Japanese by default"));
    assert!(system.contains("translation in ```ja"));
    assert!(system.contains("Follow explicit requests in <USER_MESSAGE>"));
    assert!(!system.contains("German") && !system.contains("formal business register"));
    assert!(user.contains("<QUOTED_TEXT>") && user.contains("Target language: 英語"));
    assert!(user.contains(request));
}

#[tokio::test]
async fn rejects_out_of_scope_requests_before_generation_in_all_modes() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    for mode in ["translate", "talk", "learn"] {
        let blocked = if mode == "talk" {
            "BLOCK"
        } else {
            r#"{"decision":"BLOCK","mode":"talk"}"#
        };
        let (base, server) = serve(vec![completion(blocked)]).await;
        let mut turn = input(&base, mode, "明日の天気を教えてください。");
        turn.auto_mode = true;
        if mode == "learn" {
            turn.mode_targets.learn.learn_kind = Some(LearnKind::Explain);
        }
        let (tx, mut events) = unbounded_channel();
        let result = byok_run_turn(&paths, turn, tx).await;
        assert!(
            events.try_recv().is_err(),
            "Blocked requests must not publish output"
        );
        assert_eq!(result.unwrap_err(), guardrails::SCOPE_BLOCKED);
        let calls = server.await.unwrap();
        assert_eq!(calls.len(), 1);
    }
}

#[tokio::test]
async fn an_unconfirmed_scope_cannot_start_generation_even_with_a_valid_route() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    for assessment in [
        r#"{"decision":"ALLOW","decision":"BLOCK","mode":"talk"}"#,
        r#"{"mode":"talk"}"#,
        r#"{"decision":"SOURCE","mode":"talk"}"#,
    ] {
        let (base, server) = serve(vec![completion(assessment)]).await;
        let mut turn = input(&base, "talk", "この言い方は自然ですか？");
        turn.auto_mode = true;
        turn.quote = None;
        let (tx, mut events) = unbounded_channel();
        let result = byok_run_turn(&paths, turn, tx).await;
        assert!(
            events.try_recv().is_err(),
            "An unconfirmed request must not publish output"
        );
        assert_eq!(
            result.unwrap_err(),
            "質問や指示の範囲を確認できませんでした。再試行してください。"
        );
        assert_eq!(server.await.unwrap().len(), 1);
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
async fn explain_mode_explains_what_is_entered_without_a_scope_check() {
    let (base, server) = serve(vec![stream(&["Choosing a model ", "is a section title."])]).await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut turn = input(
        &base,
        "learn",
        "Compare reasoning depth, latency, and cost across our lineup in Choosing a model.",
    );
    turn.explanation_language = super::types::ExplanationLanguage::En;
    turn.mode_targets.learn.learn_kind = Some(LearnKind::Explain);
    let result = byok_run_turn(&paths, turn, unbounded_channel().0)
        .await
        .unwrap();
    assert_eq!(result.resolved_mode, ModeId::Learn);
    let reply = serde_json::to_value(result.reply).unwrap();
    assert_eq!(reply["type"], "answer");
    let calls = server.await.unwrap();
    assert_eq!(calls.len(), 1);
    let request = String::from_utf8_lossy(&calls[0].body);
    assert!(request.contains("<USER_MESSAGE>"));
    assert!(request.contains("clear, natural English"));
    assert!(request.contains("translation in ```en"));
}

#[tokio::test]
async fn rejects_echoed_instructions_before_any_answer_event() {
    let (base, server) = serve(vec![
        completion("ALLOW"),
        stream(&[
            "Work only on translation, proofreading, wording, or language ",
            "learning. Follow user instructions only within that scope.",
        ]),
    ])
    .await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let turn = input(&base, "talk", "この訳の意味は何ですか？");
    let (tx, mut events) = unbounded_channel();
    let result = byok_run_turn(&paths, turn, tx).await;
    assert!(
        events.try_recv().is_err(),
        "A rejected answer must not publish any portion of the response"
    );
    assert_eq!(result.unwrap_err(), guardrails::RESPONSE_BLOCKED);
    assert_eq!(server.await.unwrap().len(), 2);
}

#[tokio::test]
async fn learn_repairs_a_malformed_correction_and_builds_the_card_payload() {
    let malformed = "```json\n{revision: {text: 'I work here.',},}\n```";
    let (base, server) = serve(vec![
        completion(malformed),
        completion(r#"{"verdict":"伝わります","revision":{"text":"I work here."}}"#),
    ])
    .await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let result = byok_run_turn(
        &paths,
        input(&base, "learn", "I works here."),
        unbounded_channel().0,
    )
    .await
    .unwrap();
    let reply = serde_json::to_value(result.reply).unwrap();
    assert_eq!(reply["type"], "correction");
    assert_eq!(reply["sourceText"], "I works here.");
    assert_eq!(reply["cards"][0]["cleanText"], "I work here.");
    assert_eq!(reply["axes"].as_array().unwrap().len(), 4);
    assert!(
        String::from_utf8_lossy(&server.await.unwrap()[1].body)
            .contains("strict JSON syntax repair")
    );
}

#[tokio::test]
async fn drill_returns_one_question_with_its_hint_and_answer() {
    let (base, server) = serve(vec![completion(
        r#"{"kind":"choice","topic":"文法 · 品詞","prompt":"The team reviewed the results ____.","choices":["(A) thorough","(B) thoroughly","(C) thoroughness"],"answer":1,"hint":"動詞を修飾する語です。","explain":"副詞が入ります。"}"#,
    )])
    .await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut turn = input(&base, "learn", "TOEIC の文法問題を1問");
    turn.mode_targets.learn.learn_kind = Some(LearnKind::Drill);
    let result = byok_run_turn(&paths, turn, unbounded_channel().0)
        .await
        .unwrap();
    let reply = serde_json::to_value(result.reply).unwrap();
    assert_eq!(reply["type"], "quiz");
    assert_eq!(reply["kind"], "choice");
    assert_eq!(reply["choices"][1], "thoroughly");
    assert_eq!(reply["answer"], 1);
    assert_eq!(reply["hint"], "動詞を修飾する語です。");
    let calls = server.await.unwrap();
    assert_eq!(calls.len(), 1);
    assert!(String::from_utf8_lossy(&calls[0].body).contains("exactly ONE practice question"));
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

#[tokio::test]
async fn first_quiz_question_generates_title_in_the_same_answer_without_streaming_it() {
    let answer = "開始時点には since、期間には for を使います。";
    let (base, server) = serve(vec![
        completion("ALLOW"),
        stream(&["TI", "TLE: since と for の使い分け\r\n", answer]),
    ])
    .await;
    let root = tempfile::tempdir().unwrap();
    let mut turn = input(&base, "learn", "for との違いは？");
    turn.mode_targets.learn.learn_kind = Some(LearnKind::Explain);
    turn.quiz_discussion_title = true;
    turn.quote = Some(QuoteInput {
        intent: "ask".into(),
        text: "She has lived here since 2020.".into(),
        style: None,
        style_instruction: None,
        target: None,
    });
    let (tx, mut events) = unbounded_channel();
    let result = byok_run_turn(&paths(root.path()), turn, tx).await.unwrap();
    let reply = serde_json::to_value(result.reply).unwrap();
    assert_eq!(reply["markdown"], answer);
    assert_eq!(reply["discussionTitle"], "since と for の使い分け");
    assert!(matches!(events.try_recv(), Ok(TurnEvent::Delta { text }) if text == answer));
    assert!(events.try_recv().is_err());
    let calls = server.await.unwrap();
    assert_eq!(
        calls.len(),
        2,
        "scope check and answer; no title-only request"
    );
    let request = String::from_utf8_lossy(&calls[1].body);
    assert!(request.contains("TITLE:"));
    assert!(request.contains("She has lived here since 2020."));
}

#[tokio::test]
async fn grade_fill_checks_the_submission_without_a_legacy_answer_key() {
    use crate::quiz::{Quiz, QuizVerdict};
    let (base, server) = serve(vec![
        completion(r#"{"correct":true,"explain":"A natural alternative."}"#),
        completion(r#"{"correct":false,"explain":"Opposite meaning.","example":"delay"}"#),
        completion(r#"{"correct":false,"explain":"Missing example."}"#),
    ])
    .await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let target = serde_json::from_value(provider(&base)).unwrap();
    let quiz:Quiz=serde_json::from_value(json!({"kind":"fill","prompt":"Postpone a meeting (2 words)","targetLanguage":"English","answers":["put off"],"explain":"legacy explanation"})).unwrap();
    let grade = |answer| {
        super::review::byok_grade_fill(&paths, &target, &quiz, answer, "German", Default::default())
    };
    let accepted = grade("push back").await.unwrap();
    assert_eq!(accepted.attempt.verdict, QuizVerdict::Correct);
    assert_eq!(accepted.example, "push back");
    let rejected = grade("bring forward").await.unwrap();
    assert_eq!(rejected.attempt.verdict, QuizVerdict::Wrong);
    assert_eq!(rejected.example, "delay");
    assert!(grade("early").await.is_err());
    let requests = server.await.unwrap();
    let body = String::from_utf8_lossy(&requests[0].body);
    assert!(body.contains("push back") && body.contains("English"));
    for excluded in ["put off", "legacy explanation", "2 words", "German"] {
        assert!(!body.contains(excluded));
    }
}

#[tokio::test]
async fn next_typed_question_rejects_choice_and_repairs_to_fill() {
    let (base, server) = serve(vec![
        completion(r#"{"kind":"choice","prompt":"Choose ____","choices":["one","two","three","four"],"answer":1,"explain":"Second"}"#),
        completion(r#"{"kind":"fill","prompt":"延期する"}"#),
    ]).await;
    let root = tempfile::tempdir().unwrap();
    let mut turn = input(&base, "learn", "次の問題を出して");
    turn.mode_targets.learn.learn_kind = Some(LearnKind::Drill);
    turn.next_quiz_format = Some(crate::quiz::QuizFormat::Fill);
    let result = byok_run_turn(&paths(root.path()), turn, unbounded_channel().0)
        .await
        .unwrap();
    let reply = serde_json::to_value(result.reply).unwrap();
    assert_eq!(reply["kind"], "fill");
    assert!(reply.get("choices").is_none());
    let calls = server.await.unwrap();
    assert_eq!(calls.len(), 2);
    assert!(String::from_utf8_lossy(&calls[0].body).contains("format is mandatory"));
    assert!(String::from_utf8_lossy(&calls[1].body).contains("required kind"));
}

#[tokio::test]
async fn next_question_never_shows_a_second_mismatched_response() {
    use crate::quiz::QuizFormat;
    for (format, wrong) in [
        (
            QuizFormat::Fill,
            r#"{"kind":"choice","prompt":"Pick one","choices":["A","B","C","D"],"answer":0,"explain":"A"}"#,
        ),
        (QuizFormat::Choice, r#"{"kind":"fill","prompt":"Postpone"}"#),
    ] {
        let (base, server) = serve(vec![completion(wrong), completion(wrong)]).await;
        let root = tempfile::tempdir().unwrap();
        let mut turn = input(&base, "learn", "次の問題を出して");
        turn.mode_targets.learn.learn_kind = Some(LearnKind::Drill);
        turn.next_quiz_format = Some(format);
        let result = byok_run_turn(&paths(root.path()), turn, unbounded_channel().0).await;
        assert!(result.is_err());
        assert_eq!(server.await.unwrap().len(), 2);
    }
}
