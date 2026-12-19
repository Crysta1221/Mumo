use super::*;
use crate::workspace::conversation::attachment_capabilities;

#[test]
fn attachment_capabilities_follow_the_live_mode_model_and_quote() {
    let ready = ComposerSetupState::Ready;
    let supports_image = Some(true);
    let image_only = AttachmentSupport {
        image: true,
        pdf: false,
    };
    let pdf_only = AttachmentSupport {
        image: false,
        pdf: true,
    };
    assert_eq!(
        attachment_capabilities(Mode::Talk, supports_image, true, &ready),
        image_only
    );
    assert_eq!(
        attachment_capabilities(Mode::Translate, Some(false), false, &ready),
        pdf_only
    );
    for (mode, model, quote, setup) in [
        (Mode::Translate, supports_image, true, &ready),
        (Mode::Talk, None, false, &ready),
        (Mode::Learn, supports_image, false, &ready),
        (
            Mode::Translate,
            supports_image,
            false,
            &ComposerSetupState::NoProvider,
        ),
    ] {
        assert_eq!(
            attachment_capabilities(mode, model, quote, setup),
            AttachmentSupport::NONE
        );
    }
}

#[test]
fn unified_attachment_dispatch_rules() {
    let ready = ComposerSetupState::Ready;
    let both = AttachmentSupport {
        image: true,
        pdf: true,
    };
    let pdf_only = AttachmentSupport {
        image: false,
        pdf: true,
    };
    let image_only = AttachmentSupport {
        image: true,
        pdf: false,
    };
    let none = AttachmentSupport::NONE;
    // Translate mode: both images and PDFs start translation immediately once.
    assert_eq!(
        decide_attachment_dispatch(Mode::Translate, false, &ready, both),
        AttachmentDispatch::TranslateImmediately
    );
    assert_eq!(
        decide_attachment_dispatch(Mode::Translate, true, &ready, pdf_only),
        AttachmentDispatch::TranslateImmediately
    );
    // Talk mode: images are staged in composer waiting for Send; PDFs are unsupported.
    assert_eq!(
        decide_attachment_dispatch(Mode::Talk, false, &ready, image_only),
        AttachmentDispatch::StageInComposer
    );
    assert_eq!(
        decide_attachment_dispatch(Mode::Talk, true, &ready, image_only),
        AttachmentDispatch::Blocked(AttachmentBlockReason::UnsupportedPdf)
    );
    // Learn mode: attachments are blocked.
    assert_eq!(
        decide_attachment_dispatch(Mode::Learn, false, &ready, none),
        AttachmentDispatch::Blocked(AttachmentBlockReason::LearnModeUnsupported)
    );
    // Unconfigured / reauth / unsupported model: never sends.
    assert_eq!(
        decide_attachment_dispatch(
            Mode::Translate,
            false,
            &ComposerSetupState::NoProvider,
            none
        ),
        AttachmentDispatch::Blocked(AttachmentBlockReason::NoProvider)
    );
    assert_eq!(
        decide_attachment_dispatch(
            Mode::Translate,
            true,
            &ComposerSetupState::ModelUnselected,
            none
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
            none
        ),
        AttachmentDispatch::Blocked(AttachmentBlockReason::ReauthRequired)
    );
    assert_eq!(
        decide_attachment_dispatch(Mode::Translate, false, &ready, pdf_only),
        AttachmentDispatch::Blocked(AttachmentBlockReason::UnsupportedImage)
    );
}
