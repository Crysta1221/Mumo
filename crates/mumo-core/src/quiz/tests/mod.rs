use super::*;
use serde_json::json;

#[test]
fn open_questions_do_not_grade_locally_or_reveal_an_answer() {
    let quiz: Quiz = serde_json::from_value(json!({"kind":"fill","prompt":"延期する"})).unwrap();
    assert!(quiz.question.is_valid());
    assert!(quiz.question.choice_attempt(0).is_none());
    assert_eq!(quiz.history_text(), "[出題] 延期する");
    assert_eq!(without_word_count("延期する（２語）"), "延期する");
    assert_eq!(without_word_count("postpone (two words)"), "postpone");
}

#[test]
fn choices_still_grade_locally() {
    let q = QuizQuestion::Choice {
        choices: vec!["a".into(), "b".into()],
        answer: 1,
    };
    assert_eq!(q.choice_attempt(0).unwrap().verdict, QuizVerdict::Wrong);
    assert_eq!(q.choice_attempt(1).unwrap().verdict, QuizVerdict::Correct);
    assert!(q.choice_attempt(2).is_none());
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
