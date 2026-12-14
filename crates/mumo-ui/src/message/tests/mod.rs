use super::error_detail;
use serde_json::json;

#[test]
fn quota_replies_keep_recovery_guidance_in_history() {
    let reply = json!({"code": "chatgpt_usage_limit", "message": "quota"});
    assert_eq!(
        error_detail(&reply, "fallback"),
        ui_text!("workspace.turn.usage_limit_hint")
    );
}

#[test]
fn errors_use_the_first_nonempty_detail_or_card_fallback() {
    assert_eq!(
        error_detail(&json!({"message":"timeout","error":"old"}), "fallback"),
        "timeout"
    );
    assert_eq!(
        error_detail(&json!({"message":" ", "error":"offline"}), "fallback"),
        "offline"
    );
    assert_eq!(error_detail(&json!({}), "fallback"), "fallback");
}
