use super::*;
use mumo_core::byok::{ProviderTarget, types::ProviderKind};
use std::collections::BTreeMap;

#[test]
fn changing_quantization_updates_all_shared_pins_but_not_unrelated_roles() {
    let mut settings = SettingsFile::default();
    settings.set_role_pin(Role::Translate, Some(local_reference("old")));
    settings.set_role_pin(Role::Snapshot, Some(local_reference("old")));
    settings.set_role_pin(Role::Talk, Some("remote:old".into()));
    retarget_roles(&mut settings, "old", "new");
    for role in [Role::Translate, Role::Snapshot] {
        assert_eq!(role_pin(&settings, role), Some("mumo-local:new"));
    }
    assert_eq!(role_pin(&settings, Role::Talk), Some("remote:old"));
    assert_eq!(role_pin(&settings, Role::Learn), None);
}

#[test]
fn local_picker_filters_translation_only_recommendations_and_installed_repositories() {
    let mut choices = Vec::new();
    append_recommendations(&mut choices, &[], &LocalPlan::default());
    assert_eq!(choices.len(), RECOMMENDED_LOCAL_MODELS.len());
    for role in [Role::Talk, Role::Learn] {
        let allowed: Vec<_> = choices
            .iter()
            .filter(|m| role_allows(m, role))
            .map(|m| m.name.as_str())
            .collect();
        assert_eq!(allowed, ["Qwen3 4B"]);
    }
    let installed = InstalledModel {
        id: "example".into(),
        file: "qwen.gguf".into(),
        repo: "qwen/QWEN3-4b-GGUF".into(),
        size: 1,
        profile: mumo_core::byok::managed_local::Profile::Chat,
    };
    let mut remaining = Vec::new();
    append_recommendations(&mut remaining, &[installed], &LocalPlan::default());
    assert!(remaining.iter().all(|m| m.target.translation_only));
}

#[test]
fn retry_never_chooses_between_unrelated_saved_connections() {
    let saved = |id: &str| {
        ProviderFile::new(
            id.into(),
            id.into(),
            "openai".into(),
            "https://api.openai.com/v1".into(),
        )
    };
    let providers = [saved("one"), saved("two")];
    assert!(unique_saved_retry_source(&providers, None).is_none());
    assert!(unique_saved_retry_source(&providers, Some("gone:old")).is_none());
    assert_eq!(
        unique_saved_retry_source(&providers, Some("two:old")).map(|file| file.id.as_str()),
        Some("two"),
    );
    assert_eq!(
        unique_saved_retry_source(&providers[..1], None).map(|file| file.id.as_str()),
        Some("one"),
    );
}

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
    assert_eq!(assigned[&Role::Learn], None);
    assert_eq!(assigned[&Role::Snapshot], None);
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
