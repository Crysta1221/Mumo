use super::*;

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
