use super::*;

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
        crate::harness::review::byok_grade_fill(
            &paths,
            &target,
            &quiz,
            answer,
            "German",
            Default::default(),
        )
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
