use super::*;
use mumo_core::storage::Reply;
use serde_json::json;

#[test]
fn pdf_open_failure_prompts_repick_instead_of_retry() {
    let open_err = Reply::from_value(json!({
        "type": "error",
        "code": "pdf_open_failed",
        "message": "PDF を開けませんでした。"
    }));
    assert_eq!(
        classify_pdf_error_action(open_err.error_body().unwrap()),
        PdfErrorAction::RepickPdf
    );

    let network_err = Reply::from_value(json!({
        "type": "error",
        "code": "request_failed",
        "message": "ネットワークエラー"
    }));
    assert_eq!(
        classify_pdf_error_action(network_err.error_body().unwrap()),
        PdfErrorAction::Retry
    );

    let legacy_err = Reply::from_value(json!({
        "type": "error",
        "message": "timeout"
    }));
    assert_eq!(
        classify_pdf_error_action(legacy_err.error_body().unwrap()),
        PdfErrorAction::Retry
    );
}
