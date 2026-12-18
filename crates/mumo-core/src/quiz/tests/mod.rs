use super::*;
use serde_json::json;

#[test]
fn fill_answers_follow_legacy_normalization_and_distance() {
    let question = QuizQuestion::Fill {
        answers: vec!["Walk home".into(), "sit".into()],
    };
    for (text, verdict) in [
        ("ＷＡＬＫ　　ＨＯＭＥ", QuizVerdict::Correct),
        ("wal home", QuizVerdict::Near),
        ("walx home", QuizVerdict::Near),
        ("walx hom", QuizVerdict::Wrong),
        ("bit", QuizVerdict::Wrong),
    ] {
        assert_eq!(
            question.judge(&QuizResponse::Text(text.into())),
            verdict,
            "{text}"
        );
    }
}

#[test]
fn round_trip_keeps_the_reply_shape() {
    let reply = json!({
        "type": "quiz",
        "kind": "choice",
        "prompt": "Choose",
        "explain": "Second option",
        "choices": ["one", "two"],
        "answer": 1,
        "attempt": {"verdict": "correct", "response": 1}
    });
    let quiz: Quiz = serde_json::from_value(reply.clone()).unwrap();
    assert!(quiz.question.is_valid());
    assert_eq!(quiz.question.answer_text(), Some("two"));
    assert_eq!(serde_json::to_value(quiz).unwrap(), reply);
}

#[test]
fn drill_explanation_repairs_only_nested_answer_markup() {
    let quiz: Quiz = serde_json::from_value(json!({
        "kind": "fill", "answers": ["face up to"], "prompt": "p",
        "explain": "`` `face up to` `` and `face` and `` `other` ``"
    }))
    .unwrap();
    assert_eq!(
        quiz.explanation_markdown(),
        "`face up to` and `face` and `` `other` ``"
    );
}
