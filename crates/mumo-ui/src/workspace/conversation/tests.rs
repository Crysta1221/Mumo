use super::{
    compute_setup_state,
    snapshot::{SnapshotPreflight, evaluate_snapshot_preflight},
};
use crate::{composer::ComposerSetupState, turn_config::Model};
use mumo_core::{
    byok::{
        ProviderTarget,
        types::{AuthMode, ProviderKind},
    },
    storage::Mode,
};

fn sample_model(provider_id: &str, id: &str, translation_only: bool) -> Model {
    Model {
        reference: format!("{provider_id}:{id}"),
        name: id.to_owned(),
        provider_name: provider_id.to_owned(),
        kind: ProviderKind::ManagedLocal,
        raw_model_id: id.to_owned(),
        target: ProviderTarget {
            provider_id: provider_id.to_owned(),
            kind: ProviderKind::ManagedLocal,
            base_url: String::new(),
            model: id.to_owned(),
            auth_mode: AuthMode::None,
            auth_header_name: None,
            auth_header_prefix: None,
            custom_headers: Vec::new(),
            query_params: Vec::new(),
            translation_only,
        },
        local_profile: translation_only.then(|| "plamo".to_owned()),
        supports_image: !translation_only,
        supports_pdf: false,
    }
}

#[test]
fn setup_state_distinguishes_no_provider_model_unselected_reauth_and_mode_unavailable() {
    assert_eq!(
        compute_setup_state(Mode::Translate, false, &[], None, None, None),
        ComposerSetupState::NoProvider
    );
    assert_eq!(
        compute_setup_state(Mode::Translate, true, &[], None, None, None),
        ComposerSetupState::ModelUnselected
    );
    let plamo = sample_model("mumo-local", "plamo-0.8b", true);
    let plamo_slice = std::slice::from_ref(&plamo);
    assert_eq!(
        compute_setup_state(Mode::Translate, true, plamo_slice, None, None, None),
        ComposerSetupState::ModelUnselected
    );
    assert_eq!(
        compute_setup_state(Mode::Talk, true, plamo_slice, None, None, None),
        ComposerSetupState::ModeNeedsCompatibleModel
    );
    assert_eq!(
        compute_setup_state(Mode::Learn, true, plamo_slice, None, None, None),
        ComposerSetupState::ModeNeedsCompatibleModel
    );
    assert_eq!(
        compute_setup_state(Mode::Translate, true, plamo_slice, Some(&plamo), None, None),
        ComposerSetupState::Ready
    );
    // Active model belongs to expired OAuth provider -> ReauthRequired.
    let chatgpt = sample_model("chatgpt-oauth", "gpt-5", false);
    assert_eq!(
        compute_setup_state(
            Mode::Translate,
            true,
            std::slice::from_ref(&chatgpt),
            Some(&chatgpt),
            Some("chatgpt-oauth"),
            Some("chatgpt-oauth:gpt-5"),
        ),
        ComposerSetupState::ReauthRequired {
            provider_id: "chatgpt-oauth".into()
        }
    );
    // Configured model targets expired OAuth provider -> ReauthRequired.
    assert_eq!(
        compute_setup_state(
            Mode::Translate,
            true,
            plamo_slice,
            None,
            Some("chatgpt-oauth"),
            Some("chatgpt-oauth:gpt-5"),
        ),
        ComposerSetupState::ReauthRequired {
            provider_id: "chatgpt-oauth".into()
        }
    );
    // Talk mode with only PLaMo and an unrelated expired OAuth provider (not configured)
    // still reports ModeNeedsCompatibleModel rather than falsely blocking on unrelated reauth.
    assert_eq!(
        compute_setup_state(
            Mode::Talk,
            true,
            plamo_slice,
            None,
            Some("chatgpt-oauth"),
            None,
        ),
        ComposerSetupState::ModeNeedsCompatibleModel
    );
    // Multiple providers where Gemini is usable and ChatGPT is expired (unselected) -> ModelUnselected.
    let gemini = sample_model("gemini", "gemini-2.5-flash", false);
    let both = [gemini, chatgpt];
    assert_eq!(
        compute_setup_state(
            Mode::Translate,
            true,
            &both,
            None,
            Some("chatgpt-oauth"),
            None
        ),
        ComposerSetupState::ModelUnselected
    );
}

#[test]
fn snapshot_preflight_reports_only_missing_prerequisites() {
    assert_eq!(
        evaluate_snapshot_preflight(true, true),
        SnapshotPreflight::Ready
    );
    assert_eq!(
        evaluate_snapshot_preflight(false, true),
        SnapshotPreflight::MissingOcr
    );
    assert_eq!(
        evaluate_snapshot_preflight(true, false),
        SnapshotPreflight::MissingTranslationModel
    );
    assert_eq!(
        evaluate_snapshot_preflight(false, false),
        SnapshotPreflight::MissingBoth
    );
}
