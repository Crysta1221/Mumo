use super::*;

#[test]
fn image_requests_reuse_the_saved_payload_and_validate_retries() {
    let file = Attachment {
        name: "test.png".into(),
        mime: "image/png",
        bytes: b"\x89PNG\r\n\x1a\n".to_vec(),
    };
    let mut metadata = file.metadata("session", "message");
    assert_eq!(metadata["data"], "iVBORw0KGgo=");
    assert!(image_input(&metadata, false).is_ok());
    assert!(image_input(&metadata, true).is_ok());
    metadata["data"] = json!("!!!");
    assert!(image_input(&metadata, true).is_err());
}

#[test]
fn pdf_metadata_uses_the_session_storage_reference() {
    let attachment = Attachment {
        name: "source.pdf".into(),
        mime: "application/pdf",
        bytes: b"%PDF-1.4".to_vec(),
    };
    let metadata = attachment.metadata("session", "message");
    let location: PdfLocation = serde_json::from_value(metadata["storage"].clone()).unwrap();
    assert_eq!(location.session_id, "session");
    assert_eq!(location.message_id, "message");
}

#[test]
fn unified_attachment_dispatch_rules() {
    let ready = ComposerSetupState::Ready;
    // Translate mode: both images and PDFs start translation immediately once.
    assert_eq!(
        decide_attachment_dispatch(Mode::Translate, false, &ready, (true, true)),
        AttachmentDispatch::TranslateImmediately
    );
    assert_eq!(
        decide_attachment_dispatch(Mode::Translate, true, &ready, (false, true)),
        AttachmentDispatch::TranslateImmediately
    );
    // Talk mode: images are staged in composer waiting for Send; PDFs are unsupported.
    assert_eq!(
        decide_attachment_dispatch(Mode::Talk, false, &ready, (true, false)),
        AttachmentDispatch::StageInComposer
    );
    assert_eq!(
        decide_attachment_dispatch(Mode::Talk, true, &ready, (true, false)),
        AttachmentDispatch::Blocked(AttachmentBlockReason::UnsupportedPdf)
    );
    // Learn mode: attachments are blocked.
    assert_eq!(
        decide_attachment_dispatch(Mode::Learn, false, &ready, (false, false)),
        AttachmentDispatch::Blocked(AttachmentBlockReason::LearnModeUnsupported)
    );
    // Unconfigured / reauth / unsupported model: never sends.
    assert_eq!(
        decide_attachment_dispatch(
            Mode::Translate,
            false,
            &ComposerSetupState::NoProvider,
            (false, false)
        ),
        AttachmentDispatch::Blocked(AttachmentBlockReason::NoProvider)
    );
    assert_eq!(
        decide_attachment_dispatch(
            Mode::Translate,
            true,
            &ComposerSetupState::ModelUnselected,
            (false, false)
        ),
        AttachmentDispatch::Blocked(AttachmentBlockReason::ModelUnselected)
    );
    assert_eq!(
        decide_attachment_dispatch(
            Mode::Translate,
            false,
            &ComposerSetupState::ReauthRequired {
                provider_id: "chatgpt-oauth".into()
            },
            (false, false)
        ),
        AttachmentDispatch::Blocked(AttachmentBlockReason::ReauthRequired)
    );
    assert_eq!(
        decide_attachment_dispatch(Mode::Translate, false, &ready, (false, true)),
        AttachmentDispatch::Blocked(AttachmentBlockReason::UnsupportedImage)
    );
}
