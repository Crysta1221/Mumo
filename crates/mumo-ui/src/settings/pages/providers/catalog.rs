use super::*;
use crate::{
    settings::SettingsSection,
    turn_config::{Model, models_from_catalog, ordered_provider_ids, provider_display_name},
};
use mumo_core::byok::{MANAGED_LOCAL_PROVIDER_ID, managed_local};

/// Only retain what the active page renders. The Models page never opens the keyring.
#[derive(Default)]
pub(in crate::settings) struct SettingsCatalog {
    pub(super) files: Vec<ProviderFile>,
    pub(super) local_count: Option<usize>,
    pub(in crate::settings) models: Vec<Model>,
}

#[derive(Default)]
pub(super) struct CatalogState {
    revision: u64,
    pending: bool,
    snapshot: Option<Arc<SettingsCatalog>>,
}

impl CatalogState {
    fn begin(&mut self) -> Option<u64> {
        if self.pending || self.snapshot.is_some() {
            return None;
        }
        self.pending = true;
        Some(self.revision)
    }

    fn complete(&mut self, revision: u64, catalog: SettingsCatalog) -> bool {
        if !self.pending || revision != self.revision {
            return false;
        }
        self.pending = false;
        self.snapshot = Some(Arc::new(catalog));
        true
    }
}

impl ProvidersState {
    pub(in crate::settings) fn invalidate_catalog(&mut self) {
        self.catalog = CatalogState {
            revision: self.catalog.revision.wrapping_add(1),
            ..CatalogState::default()
        };
    }
}

#[derive(Default)]
struct CatalogLoad {
    catalog: SettingsCatalog,
    keys: HashMap<String, bool>,
    oauth: HashMap<String, bool>,
    reauth: HashMap<String, bool>,
    failure: Option<String>,
}

impl CatalogLoad {
    fn read(paths: &mumo_core::paths::AppPaths, settings: &SettingsFile, models: bool) -> Self {
        let store = ProviderStore::new(paths);
        let mut load = Self::default();
        let ids = store.list_ids().unwrap_or_else(|err| {
            load.failure = Some(err.to_string());
            Vec::new()
        });
        let mut files = Vec::new();
        for id in ordered_provider_ids(settings, ids) {
            if id == MANAGED_LOCAL_PROVIDER_ID {
                continue;
            }
            match store.load(&id) {
                Ok(file) if file.kind() != Some(ProviderKind::ManagedLocal) => files.push(file),
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    load.failure.get_or_insert_with(|| format!("{id}: {err}"));
                }
            }
        }
        let local = managed_local::local_models_list(paths);
        if let Err(err) = &local {
            load.failure.get_or_insert_with(|| err.clone());
        }
        if models {
            load.catalog.models = models_from_catalog(settings, &files, &local.unwrap_or_default());
        } else {
            files.sort_by_cached_key(|provider| provider_display_name(provider).to_lowercase());
            load.catalog.files = files;
            load.catalog.local_count = local.ok().map(|list| list.len());
        }
        load
    }

    async fn with_key_presence(mut self) -> Self {
        for file in &self.catalog.files {
            let id = &file.id;
            if file.auth_mode() == Some(AuthMode::OAuth) {
                match get_oauth_status(id) {
                    Ok(status) => {
                        self.oauth
                            .insert(id.clone(), status.as_ref().is_some_and(|s| s.connected));
                        self.reauth
                            .insert(id.clone(), status.as_ref().is_some_and(|s| s.needs_reauth));
                    }
                    Err(err) => {
                        self.failure.get_or_insert(err);
                    }
                }
            } else {
                match byok_has_api_key(id.clone()).await {
                    Ok(saved) => {
                        self.keys.insert(id.clone(), saved);
                    }
                    Err(err) => {
                        self.failure.get_or_insert(err);
                    }
                }
            }
        }
        self
    }
}

impl SettingsView {
    pub(crate) fn refresh_model_metadata(&mut self, cx: &mut Context<Self>) {
        // The provider list holds raw files. Only the editor rows and role pickers
        // use classified models; leave credentials, inputs and initial sort flags alone.
        if let Some(editor) = &mut self.providers.editor {
            editor.model_catalog.get_mut().take();
            cx.notify();
        }
        if self.opened && self.active == SettingsSection::Models {
            self.providers.invalidate_catalog();
            self.request_settings_catalog(cx);
            cx.notify();
        }
    }

    pub(in crate::settings) fn settings_catalog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<Arc<SettingsCatalog>> {
        self.request_settings_catalog(cx);
        self.providers.catalog.snapshot.clone()
    }

    pub(in crate::settings) fn request_settings_catalog(&mut self, cx: &mut Context<Self>) {
        if !self.opened
            || !matches!(
                self.active,
                SettingsSection::Providers | SettingsSection::Models
            )
        {
            return;
        }
        let Some(revision) = self.providers.catalog.begin() else {
            return;
        };
        let paths = self.paths.clone();
        let settings = self.store.snapshot();
        let models = self.active == SettingsSection::Models;
        let read = self
            .runtime
            .spawn_blocking(move || CatalogLoad::read(&paths, &settings, models));
        let task = self.runtime.spawn(async move {
            let load = read.await.map_err(|err| err.to_string())?;
            Ok::<_, String>(if models {
                load
            } else {
                load.with_key_presence().await
            })
        });
        cx.spawn(async move |weak, cx| {
            let load = task
                .await
                .unwrap_or_else(|err| Err(err.to_string()))
                .unwrap_or_else(|error| CatalogLoad {
                    failure: Some(error),
                    ..CatalogLoad::default()
                });
            let _ = weak.update(cx, |this, cx| {
                if !this.providers.catalog.complete(revision, load.catalog) {
                    return;
                }
                if !models {
                    this.providers.has_key = load.keys;
                    this.providers.oauth_connected = load.oauth;
                    this.providers.oauth_reauth = load.reauth;
                }
                if let Some(err) = load.failure {
                    this.error(ui_fmt!("settings.providers.read_failed", err = err), cx);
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
}
