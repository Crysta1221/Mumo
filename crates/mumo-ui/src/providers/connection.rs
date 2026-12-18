//! Connection preflight and persistence. Each view owns its own focus, toast and navigation.
use std::{
    io,
    time::{SystemTime, UNIX_EPOCH},
};

use gpui_kit::{App, Entity, base::input::InputState};
use mumo_core::{
    byok::{
        keys::byok_store_api_key,
        models::byok_fetch_models,
        oauth::{OAuthStatus, start_chatgpt_oauth},
        types::{
            AuthMode, ByokErrorKind, FetchModelsInput, FetchModelsResult, OPENAI_OFFICIAL_BASE_URL,
            ProviderKind, ProviderTransport,
        },
    },
    storage::{ProviderFile, ProviderStore, SettingsFile, SettingsStore},
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    components::{
        SecretInput,
        provider_options::{ProviderOptions, ProviderValues, requires_api_key},
    },
    turn_config::{fetch_models_input, merge_discovered_models},
};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum SetupMode {
    Settings,
    Onboarding,
}

impl SetupMode {
    fn save_error(self, err: io::Error) -> String {
        match self {
            Self::Settings => ui_fmt!("settings.providers.validation.save_error", err = err),
            Self::Onboarding => ui_fmt!("onboarding.providers.save_failed", err = err),
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ConnectionFieldError {
    Url,
    InvalidUrl,
    ApiKey,
    RejectedKey,
}

impl ConnectionFieldError {
    pub(crate) fn message(&self) -> &'static str {
        match self {
            Self::Url => ui_text!("settings.providers.validation.base_url_required"),
            Self::InvalidUrl => ui_text!("settings.providers.validation.invalid_url"),
            Self::ApiKey => ui_text!("settings.providers.validation.api_key_input_required"),
            Self::RejectedKey => ui_text!("settings.providers.validation.rejected_key"),
        }
    }
}

pub(crate) struct Draft {
    transport: ProviderTransport,
    key: Option<String>,
}

pub(crate) fn option_values(file: &ProviderFile) -> Option<(AuthMode, ProviderValues)> {
    let transport = ProviderTransport::from_file(file)?;
    Some((
        transport.auth_mode,
        ProviderValues {
            auth_header_name: transport.auth_header_name,
            auth_header_prefix: transport.auth_header_prefix,
            custom_headers: transport.custom_headers,
            query_params: transport.query_params,
        },
    ))
}

fn draft_key(auth: AuthMode, value: &str) -> Option<String> {
    let value = value.trim();
    (auth != AuthMode::None && !value.is_empty()).then(|| value.to_owned())
}

impl Draft {
    pub(crate) fn read(
        kind: ProviderKind,
        url: &Entity<InputState>,
        key: &SecretInput,
        options: &ProviderOptions,
        cx: &App,
    ) -> Self {
        let values = options.values(cx);
        let key = draft_key(options.auth_mode, &key.field().read(cx).value());
        Self {
            key,
            transport: ProviderTransport {
                provider_id: String::new(),
                kind,
                base_url: url.read(cx).value().trim().to_owned(),
                auth_mode: options.auth_mode,
                auth_header_name: values.auth_header_name,
                auth_header_prefix: values.auth_header_prefix,
                custom_headers: values.custom_headers,
                query_params: values.query_params,
            },
        }
    }

    pub(crate) fn test_input(
        mut self,
        existing: Option<&str>,
        can_reuse_key: bool,
    ) -> Result<FetchModelsInput, ConnectionFieldError> {
        self.validate(can_reuse_key)?;
        self.transport.provider_id = existing
            .map(str::to_owned)
            .unwrap_or_else(|| format!("draft-{}", Uuid::new_v4()));
        Ok(self.transport.fetch_models_input(self.key))
    }

    pub(crate) fn validate(&self, can_reuse_key: bool) -> Result<(), ConnectionFieldError> {
        if self.transport.base_url.is_empty() {
            return Err(ConnectionFieldError::Url);
        }
        if !self.transport.has_valid_base_url() {
            return Err(ConnectionFieldError::InvalidUrl);
        }
        if self.key.is_none()
            && !can_reuse_key
            && requires_api_key(self.transport.kind, self.transport.auth_mode)
        {
            return Err(ConnectionFieldError::ApiKey);
        }
        Ok(())
    }

    pub(crate) fn into_edit(
        mut self,
        id: &str,
        name: String,
        preset_id: &str,
        previous: Option<&ProviderFile>,
        mode: SetupMode,
    ) -> (ProviderFile, Option<String>) {
        self.transport.provider_id = id.to_owned();
        let mut file = previous.cloned().unwrap_or_default();
        self.transport.write_to(&mut file);
        file.name = name;
        if previous.is_none() || mode == SetupMode::Onboarding {
            file.enabled = true;
            file.set_preset_id(preset_id);
        }
        (file, self.key)
    }
}

pub(crate) fn register_provider_id(settings: &mut SettingsFile, id: &str) {
    let ids = settings
        .extra
        .entry("providerIds".into())
        .or_insert_with(|| json!([]));
    if !ids.is_array() {
        *ids = json!([]);
    }
    if let Some(ids) = ids.as_array_mut() {
        ids.retain(Value::is_string);
        if !ids.iter().any(|existing| existing.as_str() == Some(id)) {
            ids.push(Value::String(id.to_owned()));
        }
    }
}

pub(crate) fn mark_chatgpt_welcome(settings: &mut SettingsFile) -> bool {
    settings
        .extra
        .insert("chatgptWelcomeShown".into(), Value::Bool(true))
        != Some(Value::Bool(true))
}

pub(crate) fn format_byok_error(err: &str) -> String {
    ByokErrorKind::strip_prefix(err).to_owned()
}

/// Keep the settings file and keyring under the provider store's rollback boundary.
pub(crate) fn save_edit(
    store: &ProviderStore,
    settings: &SettingsStore,
    file: &ProviderFile,
    previous: Option<&ProviderFile>,
    key: Option<String>,
    mode: SetupMode,
) -> io::Result<bool> {
    store.save_edit(file, previous, mode == SetupMode::Settings, || {
        settings.patch_with_cleanup(
            |settings| register_provider_id(settings, &file.id),
            || {
                if let Some(key) = key {
                    byok_store_api_key(&file.id, Some(&key)).map_err(io::Error::other)?;
                }
                Ok(())
            },
        )
    })
}

pub(crate) async fn refresh_models(
    store: &ProviderStore,
    file: &mut ProviderFile,
    mode: SetupMode,
) -> Result<(), String> {
    let input = fetch_models_input(file)
        .ok_or_else(|| ui_text!("settings.providers.refresh.connection_auth_error").to_owned())?;
    let result = byok_fetch_models(input).await;
    persist_discovery(store, file, mode, result)
}

fn persist_discovery(
    store: &ProviderStore,
    file: &mut ProviderFile,
    mode: SetupMode,
    result: Result<FetchModelsResult, String>,
) -> Result<(), String> {
    let mut next = file.clone();
    let result = merge_discovered_models(&file.models, result).map(|models| {
        next.models = models;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        now.as_millis() as u64
    });
    next.record_connection_result(result.as_ref().ok().copied());
    store
        .save_if_current(&next, file)
        .map_err(|err| mode.save_error(err))?;
    *file = next;
    result.map(|_| ())
}

/// A failed discovery does not undo a valid login. Retain its ID so the user can retry.
pub(crate) struct OAuthLogin {
    pub(crate) file: ProviderFile,
    pub(crate) status: OAuthStatus,
    pub(crate) fetch_error: Option<String>,
}

fn oauth_file(
    id: &str,
    preset_id: &str,
    preset_name: &str,
    previous: Option<&ProviderFile>,
    mode: SetupMode,
) -> ProviderFile {
    let draft = Draft {
        transport: ProviderTransport {
            auth_mode: AuthMode::OAuth,
            ..ProviderTransport::new(
                String::new(),
                ProviderKind::Openai,
                OPENAI_OFFICIAL_BASE_URL.to_owned(),
            )
        },
        key: None,
    };
    let name = previous
        .filter(|file| mode == SetupMode::Settings && !file.name.trim().is_empty())
        .map_or(preset_name, |file| file.name.as_str());
    draft
        .into_edit(id, name.to_owned(), preset_id, previous, mode)
        .0
}

pub(crate) async fn sign_in(
    store: &ProviderStore,
    id: &str,
    preset_id: &str,
    preset_name: &str,
    previous: Option<&ProviderFile>,
    mode: SetupMode,
) -> Result<OAuthLogin, String> {
    if let Some(old) = previous {
        store
            .check_current(old)
            .map_err(|err| mode.save_error(err))?;
    }
    let status = start_chatgpt_oauth(id).await?;
    let mut file = oauth_file(id, preset_id, preset_name, previous, mode);
    store
        .save_edit(&file, previous, false, || Ok(()))
        .map_err(|err| mode.save_error(err))?;
    let fetch_error = refresh_models(store, &mut file, mode).await.err();
    Ok(OAuthLogin {
        file,
        status,
        fetch_error,
    })
}

#[cfg(test)]
mod tests;
