use super::*;

#[test]
fn turn_error_classification_separates_pdf_open_reauth_usage_limit_and_network() {
    let (code, msg) = classify_turn_error(&format!(
        "{}PDF を開けませんでした。encrypted",
        attachment::PDF_OPEN_ERROR_PREFIX
    ));
    assert_eq!(code, "pdf_open_failed");
    assert_eq!(msg, "PDF を開けませんでした。encrypted");

    let (code, msg) = classify_turn_error("MUMO_OAUTH_REAUTH:再サインインしてください。");
    assert_eq!(code, "oauth_reauth_required");
    assert_eq!(msg, "再サインインしてください。");

    let (code, msg) = classify_turn_error("MUMO_CHATGPT_USAGE_LIMIT:上限に達しました。");
    assert_eq!(code, "chatgpt_usage_limit");
    assert_eq!(msg, "上限に達しました。");

    let (code, msg) = classify_turn_error("network timeout");
    assert_eq!(code, "request_failed");
    assert_eq!(msg, "network timeout");
}
