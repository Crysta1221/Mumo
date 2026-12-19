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
    pub(crate) fn refresh_model_metadata(&mut self, cx: &mut Context<Self>) {
        let Some(catalog) = &self.catalog else {
            // Supersede an in-flight setup load without dropping its role assignment request.
            let local = self
                .local_setup
                .as_ref()
                .map(|state| state.installed.clone());
            self.refresh_catalog(local, false, cx);
            return;
        };

        // Reclassify the visible snapshot, including unsaved providers. Do not run
        // default role assignment again or clear a picker's active selection.
        let providers = Arc::clone(&catalog.providers);
        let local = catalog.local.clone();
        let settings = self.store.snapshot();
        self.catalog_request = self.catalog_request.wrapping_add(1);
        let request = self.catalog_request;
        let task = self
            .runtime
            .spawn_blocking(move || Catalog::from_sources(&settings, providers, local));
        cx.spawn(async move |weak, cx| {
            let Ok(catalog) = task.await else {
                return;
            };
            let _ = weak.update(cx, |this, cx| {
                if this.catalog_request == request {
                    this.catalog = Some(catalog);
                    cx.notify();
                }
            });
        })
        .detach();
    }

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
mod tests;
