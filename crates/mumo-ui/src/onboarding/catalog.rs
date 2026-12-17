use mumo_core::{
    byok::managed_local::{self, InstalledModel},
    paths::AppPaths,
    storage::{ProviderFile, ProviderStore, SettingsFile},
};

use gpui_kit::Context;
use std::sync::Arc;

use crate::turn_config::{Model, merged_provider_ids, models_from_catalog};

use super::{OnboardingView, Step};

#[derive(Default)]
pub(super) struct Catalog {
    pub providers: Arc<[ProviderFile]>,
    pub local: Option<Arc<[InstalledModel]>>,
    pub models: Vec<Model>,
}

impl Catalog {
    fn read(
        paths: &AppPaths,
        settings: &SettingsFile,
        local: Option<Arc<[InstalledModel]>>,
        pending: Option<ProviderFile>,
    ) -> Self {
        let store = ProviderStore::new(paths);
        let mut providers: Vec<_> = merged_provider_ids(&store, settings)
            .iter()
            .filter_map(|id| store.load(id).ok())
            .collect();
        if let Some(pending) = pending {
            if let Some(previous) = providers
                .iter_mut()
                .find(|provider| provider.id == pending.id)
            {
                *previous = pending;
            } else {
                providers.push(pending);
            }
        }
        let local = local.or_else(|| managed_local::local_models_list(paths).ok().map(Arc::from));
        Self::from_sources(settings, providers.into(), local)
    }

    fn from_sources(
        settings: &SettingsFile,
        providers: Arc<[ProviderFile]>,
        local: Option<Arc<[InstalledModel]>>,
    ) -> Self {
        let models =
            models_from_catalog(settings, &providers, local.as_deref().unwrap_or_default());
        Self {
            providers,
            local,
            models,
        }
    }
}

impl OnboardingView {
    pub(super) fn refresh_catalog(
        &mut self,
        local: Option<Arc<[InstalledModel]>>,
        assign_roles: bool,
        cx: &mut Context<Self>,
    ) {
        self.catalog = None;
        self.assign_roles_after_catalog |= assign_roles;
        self.catalog_request = self.catalog_request.wrapping_add(1);
        let request = self.catalog_request;
        let paths = self.paths.clone();
        let settings = self.store.snapshot();
        let pending = self
            .pending_provider
            .as_ref()
            .map(|pending| pending.file.clone());
        let task = self
            .runtime
            .spawn_blocking(move || Catalog::read(&paths, &settings, local, pending));
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |this, cx| {
                if this.catalog_request != request {
                    return;
                }
                let catalog = match result {
                    Ok(catalog) => catalog,
                    Err(error) => {
                        this.show_error(error.to_string(), cx);
                        Catalog::default()
                    }
                };
                this.catalog = Some(catalog);
                let assign_roles = std::mem::take(&mut this.assign_roles_after_catalog);
                if assign_roles || matches!(this.step, Step::Models) {
                    this.ensure_default_role_models(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
