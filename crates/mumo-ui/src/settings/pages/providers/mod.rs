use crate::components::provider_options::{GATEWAY_KINDS, ProviderOptions, ProviderValues};
use crate::providers::{
    Draft, MissingField, OTHER_PRESETS, PRIMARY_PRESETS, ProviderPreset, SetupMode, api_key_guide,
    format_byok_error, key_placeholder, mark_chatgpt_welcome, option_values, presets,
    refresh_models, register_provider_id, render_api_key_guide, render_chatgpt_sign_in_button,
    render_chatgpt_usage_banner, render_chatgpt_welcome, save_edit, sign_in,
};
mod catalog;
mod confirmation;
mod editor;
pub(in crate::settings) mod local_models;
mod models;
mod page;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, FontWeight,
    InteractiveElement, IntoElement, ParentElement, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window,
    base::input::{Input, InputEvent, InputState},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
#[cfg(test)]
use mumo_core::{byok::types::OPENAI_OFFICIAL_BASE_URL, paths::AppPaths};
use mumo_core::{
    byok::{
        keys::{byok_has_api_key, byok_read_api_key, byok_store_api_key},
        models::byok_test_connection,
        oauth::{
            OAuthStatus, delete_oauth_credentials, oauth_status as get_oauth_status,
            sign_out_chatgpt_oauth,
        },
        types::{AuthMode, ByokErrorKind, ProviderKind},
    },
    storage::{ModelFlag, ProviderFile, ProviderModel, ProviderStore, SettingsFile},
    theme::ThemePalette,
};
use serde_json::Value;
#[cfg(test)]
use uuid::Uuid;

use crate::{
    assets::{PhosphorIcon as I, icon, spinning_svg},
    components::{
        ButtonSize, ButtonVariant, SelectOption, mumo_button, mumo_select, mumo_switch,
        reveal::reveal_lazy, with_tooltip,
    },
    motion::rgba_alpha,
    turn_config::classify_provider_models,
};

use crate::settings::{
    SettingsChange, SettingsEvent, SettingsView,
    parts::{
        back_button, empty_note, field_label, group_row, group_surface, input_shell, logo_tile,
        row_copy, section_heading, settings_group, settings_subpage, surface_border,
    },
};

mod actions;
#[cfg(test)]
mod tests;

fn kind_label(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Openai => "OpenAI",
        ProviderKind::Anthropic => "Anthropic",
        ProviderKind::AnthropicCompat => {
            ui_text!("settings.providers.protocol.anthropic_compatible")
        }
        ProviderKind::Gemini => "Gemini",
        ProviderKind::Groq => "Groq",
        ProviderKind::Xai => "xAI",
        ProviderKind::OpenaiCompat => ui_text!("settings.providers.protocol.openai_compatible"),
        ProviderKind::Ollama => "Ollama",
        ProviderKind::ManagedLocal => ui_text!("settings.providers.local_llm"),
    }
}

pub(crate) use crate::components::provider_options::requires_api_key;

pub(in crate::settings) struct ProviderEditorState {
    pub(in crate::settings) editing_id: Option<String>,
    saved_provider: Option<Arc<ProviderFile>>,
    model_catalog: std::cell::RefCell<Option<models::ModelCatalog>>,
    pub(in crate::settings) logo_id: String,
    pub(in crate::settings) preset_name: String,
    pub(in crate::settings) is_gateway: bool,
    pub(in crate::settings) kind: ProviderKind,
    pub(in crate::settings) name_input: Entity<InputState>,
    pub(in crate::settings) url_input: Entity<InputState>,
    pub(in crate::settings) key_input: crate::components::SecretInput,
    pub(in crate::settings) options: ProviderOptions,
    pub(in crate::settings) advanced_open: bool,
    pub(in crate::settings) key_guide_open: bool,
    pub(in crate::settings) key_saved: bool,
    pub(in crate::settings) oauth_status: OAuthStatus,
    pub(in crate::settings) oauth_signing_in: bool,
    pub(in crate::settings) models_fetch_failed: bool,
    pub(in crate::settings) usage_limit_reached: bool,
    key_editing: bool,
    original_key: Option<String>,
    pub(in crate::settings) busy: bool,
    pub(in crate::settings) confirm_delete_provider: bool,
    pub(in crate::settings) confirm_delete_key: bool,
    pub(in crate::settings) scroll: ScrollHandle,
    // Model management state when editing a saved provider:
    pub(in crate::settings) model_search: Entity<InputState>,
    pub(in crate::settings) adding_model: bool,
    pub(in crate::settings) manual_model_input: Entity<InputState>,
    pub(in crate::settings) deleting_model: Option<String>,
    pub(in crate::settings) initial_enabled: HashMap<String, bool>,
}

pub(in crate::settings) struct ProvidersState {
    catalog: catalog::CatalogState,
    chatgpt_welcome: bool,
    pub(in crate::settings) choosing_preset: bool,
    pub(in crate::settings) other_presets_open: bool,
    preset_scroll: ScrollHandle,
    pub(in crate::settings) has_key: HashMap<String, bool>,
    pub(in crate::settings) oauth_connected: HashMap<String, bool>,
    pub(in crate::settings) oauth_reauth: HashMap<String, bool>,
    pub(in crate::settings) testing: HashSet<String>,
    pub(in crate::settings) editor: Option<ProviderEditorState>,
}

impl ProvidersState {
    pub(in crate::settings) fn new() -> Self {
        Self {
            catalog: catalog::CatalogState::default(),
            chatgpt_welcome: false,
            choosing_preset: false,
            other_presets_open: true,
            preset_scroll: ScrollHandle::new(),
            has_key: HashMap::new(),
            oauth_connected: HashMap::new(),
            oauth_reauth: HashMap::new(),
            testing: HashSet::new(),
            editor: None,
        }
    }
}

#[derive(Clone, Copy)]
enum StatusTone {
    Muted,
    Connected,
    Warn,
}

fn provider_status(provider: &ProviderFile, state: &ProvidersState) -> (String, StatusTone) {
    if state.testing.contains(&provider.id) {
        return (
            ui_text!("settings.providers.provider_status.connection").into(),
            StatusTone::Muted,
        );
    }
    let kind = provider.kind().unwrap_or(ProviderKind::OpenaiCompat);
    let auth = provider.auth_mode().unwrap_or_default();
    if auth == AuthMode::OAuth {
        let needs_reauth = state
            .oauth_reauth
            .get(&provider.id)
            .copied()
            .unwrap_or(false);
        if needs_reauth {
            return (
                ui_text!("settings.providers.provider_status.oauth_reauth_required").into(),
                StatusTone::Warn,
            );
        }
        let connected = state
            .oauth_connected
            .get(&provider.id)
            .copied()
            .unwrap_or(true);
        if !connected {
            return (
                ui_text!("settings.providers.provider_status.oauth_required").into(),
                StatusTone::Warn,
            );
        }
    }
    let saved_key = state.has_key.get(&provider.id).copied().unwrap_or(true);
    if requires_api_key(kind, auth) && !saved_key {
        return (
            ui_text!("settings.providers.provider_status.key_settings").into(),
            StatusTone::Warn,
        );
    }
    if provider.was_verified() {
        return (
            ui_fmt!(
                "settings.providers.provider_status.connection_model",
                provider.models.len()
            ),
            StatusTone::Connected,
        );
    }
    (
        ui_fmt!("settings.providers.model_count", provider.models.len()),
        StatusTone::Muted,
    )
}
