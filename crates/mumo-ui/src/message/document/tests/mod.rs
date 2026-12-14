use super::*;
use serde_json::json;

#[test]
fn pdf_open_failure_prompts_repick_instead_of_retry() {
    let open_err = json!({
        "type": "error",
        "code": "pdf_open_failed",
        "message": "PDF を開けませんでした。"
    });
    assert_eq!(
        classify_pdf_error_action(&open_err),
        PdfErrorAction::RepickPdf
    );

    let network_err = json!({
        "type": "error",
        "code": "request_failed",
        "message": "ネットワークエラー"
    });
    assert_eq!(
        classify_pdf_error_action(&network_err),
        PdfErrorAction::Retry
    );

    let legacy_err = json!({
        "type": "error",
        "message": "timeout"
    });
    assert_eq!(
        classify_pdf_error_action(&legacy_err),
        PdfErrorAction::Retry
    );
}
