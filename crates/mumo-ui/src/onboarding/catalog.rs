use mumo_core::{
    byok::{
        managed_local::{self, InstalledModel},
        oauth::oauth_status,
        types::AuthMode,
    },
    paths::AppPaths,
    storage::{ProviderFile, ProviderStore, SettingsFile},
};

use gpui_kit::Context;
use std::sync::Arc;

use crate::{
    providers::PRIMARY_PRESETS,
    turn_config::{Model, merged_provider_ids, models_from_catalog},
};

use super::{OnboardingView, Step};

#[derive(Default)]
pub(super) struct Catalog {
    pub providers: Vec<ProviderFile>,
    pub local: Option<Arc<[InstalledModel]>>,
    pub models: Vec<Model>,
    pub has_chatgpt_oauth: bool,
    chatgpt_connected: bool,
}

impl Catalog {
    fn read(
        paths: &AppPaths,
        settings: &SettingsFile,
        local: Option<Arc<[InstalledModel]>>,
    ) -> Self {
        let store = ProviderStore::new(paths);
        let providers: Vec<_> = merged_provider_ids(&store, settings)
            .iter()
            .filter_map(|id| store.load(id).ok())
            .collect();
        let local = local.or_else(|| managed_local::local_models_list(paths).ok().map(Arc::from));
        let models =
            models_from_catalog(settings, &providers, local.as_deref().unwrap_or_default());
        let has_chatgpt_oauth = providers
            .iter()
            .any(|file| file.enabled && file.auth_mode() == Some(AuthMode::OAuth));
        let chatgpt_connected = PRIMARY_PRESETS
            .iter()
            .find(|preset| preset.default_auth_mode == AuthMode::OAuth)
            .and_then(|preset| preset.existing(&providers))
            .and_then(|provider| oauth_status(&provider.id).ok().flatten())
            .is_some_and(|status| status.connected && !status.needs_reauth);
        Self {
            providers,
            local,
            models,
            has_chatgpt_oauth,
            chatgpt_connected,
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
        let task = self
            .runtime
            .spawn_blocking(move || Catalog::read(&paths, &settings, local));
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
                this.chatgpt_connected = catalog.chatgpt_connected;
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
        let catalog = Catalog::read(&paths, &SettingsFile::default(), Some(Arc::clone(&local)));
        assert!(Arc::ptr_eq(catalog.local.as_ref().unwrap(), &local));
        assert!(catalog.providers.is_empty());
        assert_eq!(catalog.models.len(), 1);
        assert_eq!(catalog.models[0].raw_model_id, local[0].id);
        assert!(catalog.models[0].target.translation_only);
    }
}
