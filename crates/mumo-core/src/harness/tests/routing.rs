use super::*;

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
async fn explain_mode_explains_what_is_entered_without_a_scope_check() {
    let (base, server) = serve(vec![stream(&["Choosing a model ", "is a section title."])]).await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut turn = input(
        &base,
        "learn",
        "Compare reasoning depth, latency, and cost across our lineup in Choosing a model.",
    );
    turn.explanation_language = crate::harness::types::ExplanationLanguage::En;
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
