use super::*;
use serde_json::json;

#[test]
fn includes_old_and_future_history_but_not_superseded_quizzes() {
    let legacy = Reply::from_value(
        json!({"text": "", "markdown": "fallback", "sourceText": "lower priority"}),
    );
    assert_eq!(history_text(&legacy).as_deref(), Some("fallback"));
    let quiz = Reply::from_value(json!({
        "type": "quiz", "kind": "fill", "prompt": "Prompt", "answers": ["answer"],
        "explain": "Explanation", "superseded": true
    }));
    assert!(history_text(&quiz).is_none());
}
