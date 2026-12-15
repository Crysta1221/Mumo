use super::error_detail;
use mumo_core::storage::Reply;
use serde_json::json;

#[test]
fn quota_replies_keep_recovery_guidance_in_history() {
    let reply = Reply::error("chatgpt_usage_limit", "quota".into());
    assert_eq!(
        error_detail(reply.error_body().unwrap(), "fallback"),
        ui_text!("workspace.turn.usage_limit_hint")
    );
}

#[test]
fn errors_use_the_first_nonempty_detail_or_card_fallback() {
    for (fixture, expected) in [
        (
            json!({"type": "error", "message": "timeout", "error": "old"}),
            "timeout",
        ),
        (
            json!({"type": "error", "message": " ", "error": "offline"}),
            "offline",
        ),
        (json!({"type": "error"}), "fallback"),
    ] {
        let reply = Reply::from_value(fixture);
        assert_eq!(
            error_detail(reply.error_body().unwrap(), "fallback"),
            expected
        );
    }
}
