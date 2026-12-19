use super::*;

#[test]
fn metadata_refresh_keeps_pending_provider_and_model_flags_without_saving() {
    use mumo_core::storage::ModelFlag;
    use serde_json::json;

    let fixture = std::env::temp_dir().join(format!("mumo-catalog-{}", uuid::Uuid::new_v4()));
    let paths = AppPaths::new(fixture.join("config"), fixture.join("data"));
    let mut pending = ProviderFile::new(
        "draft".into(),
        "Draft".into(),
        "openai".into(),
        "https://api.openai.com/v1".into(),
    );
    pending.models = vec![
        json!({"id": "custom-a", "manual": true}).into(),
        json!({"id": "custom-b", "manual": true}).into(),
    ];
    pending.set_model_flag(ModelFlag::Disabled, "custom-b", true);
    let settings = SettingsFile::default();
    let initial = Catalog::read(&paths, &settings, Some(Arc::from([])), Some(pending));
    let refreshed = Catalog::from_sources(&settings, initial.providers.clone(), initial.local);
    assert!(Arc::ptr_eq(&initial.providers, &refreshed.providers));
    assert_eq!(refreshed.models.len(), 1);
    assert_eq!(refreshed.models[0].reference, "draft:custom-a");
    assert!(ProviderStore::new(&paths).load("draft").is_err());
}

#[test]
fn installed_models_are_shared_with_the_catalog_that_selects_roles() {
    let fixture = std::env::temp_dir().join(format!("mumo-catalog-{}", uuid::Uuid::new_v4()));
    let paths = AppPaths::new(fixture.join("config"), fixture.join("data"));
    let local: Arc<[InstalledModel]> = Arc::from([InstalledModel {
        id: "local-test".into(),
        repo: "test/model".into(),
        file: "model.gguf".into(),
        size: 10,
        profile: managed_local::Profile::Plamo,
    }]);
    let catalog = Catalog::read(
        &paths,
        &SettingsFile::default(),
        Some(Arc::clone(&local)),
        None,
    );
    assert!(Arc::ptr_eq(catalog.local.as_ref().unwrap(), &local));
    assert!(catalog.providers.is_empty());
    assert_eq!(catalog.models.len(), 1);
    assert_eq!(catalog.models[0].raw_model_id, local[0].id);
    assert!(catalog.models[0].target.translation_only);
}
