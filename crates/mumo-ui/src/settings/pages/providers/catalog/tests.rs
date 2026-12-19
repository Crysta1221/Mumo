use super::*;

#[test]
fn invalidation_drops_stale_results_and_coalesces_repeated_renders() {
    let mut providers = ProvidersState::new();
    let first = providers.catalog.begin().unwrap();
    assert!(providers.catalog.begin().is_none());
    providers.invalidate_catalog();
    let second = providers.catalog.begin().unwrap();
    assert!(
        !providers
            .catalog
            .complete(first, SettingsCatalog::default())
    );
    assert!(
        providers
            .catalog
            .complete(second, SettingsCatalog::default())
    );
    assert!(providers.catalog.begin().is_none());
    providers.invalidate_catalog();
    assert!(providers.catalog.snapshot.is_none());
}
