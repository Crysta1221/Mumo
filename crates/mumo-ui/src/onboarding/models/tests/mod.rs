use super::*;
use mumo_core::byok::{ProviderTarget, types::ProviderKind};
use std::collections::BTreeMap;

fn make_model(provider: &str, id: &str, translation_only: bool) -> Model {
    Model {
        reference: format!("{provider}:{id}"),
        name: id.to_owned(),
        provider_name: provider.to_owned(),
        kind: ProviderKind::ManagedLocal,
        raw_model_id: id.to_owned(),
        target: ProviderTarget {
            provider_id: provider.to_owned(),
            kind: ProviderKind::ManagedLocal,
            base_url: String::new(),
            model: id.to_owned(),
            auth_mode: Default::default(),
            auth_header_name: None,
            auth_header_prefix: None,
            custom_headers: Vec::new(),
            query_params: Vec::new(),
            translation_only,
        },
        local_profile: None,
        supports_image: false,
        supports_pdf: false,
    }
}

#[test]
fn translation_only_model_is_never_assigned_to_talk_or_learn() {
    let models = vec![make_model("mumo-local", "plamo-3-translate-0.8b", true)];
    let settings = SettingsFile::default();
    let assigned: BTreeMap<_, _> =
        compute_role_assignments(&models, settings.model_settings()).collect();

    assert_eq!(
        assigned.get(&Role::Translate).and_then(|v| v.as_deref()),
        Some("mumo-local:plamo-3-translate-0.8b")
    );
    assert_eq!(assigned.get(&Role::Talk).and_then(|v| v.as_deref()), None);
    assert_eq!(assigned.get(&Role::Learn).and_then(|v| v.as_deref()), None);
}

#[test]
fn preserves_existing_manual_selections_when_not_overwriting() {
    let models = vec![
        make_model("gemini", "gemini-2.5-flash", false),
        make_model("chatgpt-oauth", "gpt-5.4", false),
    ];
    let mut settings = SettingsFile::default();
    for role in [Role::Translate, Role::Talk] {
        settings.set_role_pin(role, Some("chatgpt-oauth:gpt-5.4".into()));
    }
    let assigned: BTreeMap<_, _> =
        compute_role_assignments(&models, settings.model_settings()).collect();
    assert_eq!(
        assigned.get(&Role::Translate).and_then(|v| v.as_deref()),
        Some("chatgpt-oauth:gpt-5.4")
    );
    assert_eq!(
        assigned.get(&Role::Talk).and_then(|v| v.as_deref()),
        Some("chatgpt-oauth:gpt-5.4")
    );
    assert_eq!(
        assigned.get(&Role::Learn).and_then(|v| v.as_deref()),
        Some("gemini:gemini-2.5-flash")
    );
}

#[test]
fn strips_invalid_translation_only_pin_from_talk_and_learn() {
    let models = vec![make_model("mumo-local", "plamo-3-translate-0.8b", true)];
    let mut settings = SettingsFile::default();
    for role in [Role::Translate, Role::Talk, Role::Learn] {
        settings.set_role_pin(role, Some("mumo-local:plamo-3-translate-0.8b".into()));
    }
    let assigned: BTreeMap<_, _> =
        compute_role_assignments(&models, settings.model_settings()).collect();
    assert_eq!(
        assigned.get(&Role::Translate).and_then(|v| v.as_deref()),
        Some("mumo-local:plamo-3-translate-0.8b")
    );
    assert_eq!(assigned.get(&Role::Talk).and_then(|v| v.as_deref()), None);
    assert_eq!(assigned.get(&Role::Learn).and_then(|v| v.as_deref()), None);
}
