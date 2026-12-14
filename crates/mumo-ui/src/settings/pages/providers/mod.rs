use crate::components::provider_options::{GATEWAY_KINDS, ProviderOptions, ProviderValues};
mod auth_ui;
mod confirmation;
pub(crate) use auth_ui::{
    render_api_key_guide, render_chatgpt_sign_in_button, render_chatgpt_usage_banner,
    render_chatgpt_welcome,
};

mod editor;
pub(in crate::settings) mod local_models;
mod models;
mod page;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, Focusable as _, FontWeight,
    InteractiveElement, IntoElement, ParentElement, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window,
    base::input::{Input, InputEvent, InputState},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    byok::{
        keys::{byok_has_api_key, byok_read_api_key, byok_store_api_key},
        models::{byok_fetch_models, byok_test_connection},
        oauth::{
            OAuthStatus, delete_oauth_credentials, oauth_status as get_oauth_status,
            sign_out_chatgpt_oauth, start_chatgpt_oauth,
        },
        types::{
            AuthMode, ByokErrorKind, CHATGPT_USAGE_SETTINGS_URL, FetchModelsInput, NameValuePair,
            OPENAI_OFFICIAL_BASE_URL, ProviderKind,
        },
    },
    paths::AppPaths,
    storage::{ProviderFile, ProviderStore, SettingsFile},
    theme::ThemePalette,
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    assets::{PhosphorIcon as I, icon, mono_logo_svg, spinning_svg},
    components::{
        ButtonSize, ButtonVariant, SelectOption, mumo_button, mumo_icon_button, mumo_select,
        mumo_switch, reveal::reveal_lazy, with_tooltip,
    },
    motion::rgba_alpha,
    turn_config::{
        classify_provider_models, fetch_models_input, merge_discovered_models, merged_provider_ids,
    },
};

use crate::settings::{
    SettingsChange, SettingsEvent, SettingsView,
    parts::{
        back_button, empty_note, field_label, group_row, group_surface, input_shell, logo_tile,
        row_copy, section_heading, settings_group, settings_subpage, surface_border,
    },
};

mod actions;
mod presets;
#[cfg(test)]
mod tests;

pub(crate) use presets::{
    ApiKeyGuide, OTHER_PRESETS, PRIMARY_PRESETS, ProviderPreset, api_key_guide,
};

pub(crate) fn mark_chatgpt_welcome(settings: &mut SettingsFile) -> bool {
    settings
        .extra
        .insert("chatgptWelcomeShown".into(), json!(true))
        != Some(json!(true))
}

/// Returns true when any saved enabled provider uses ChatGPT OAuth.
pub(crate) fn has_chatgpt_oauth_provider(paths: &AppPaths) -> bool {
    let store = ProviderStore::new(paths);
    let Ok(ids) = store.list_ids() else {
        return false;
    };
    ids.into_iter().any(|id| {
        store.load(&id).is_ok_and(|file| {
            file.enabled && parse_auth_mode(file.extra.get("authMode")) == AuthMode::OAuth
        })
    })
}

/// Strips internal BYOK classification prefixes before presenting error text in the UI.
pub(crate) fn format_byok_error(err: &str) -> String {
    ByokErrorKind::strip_prefix(err).to_owned()
}

fn parse_kind(raw: &str) -> ProviderKind {
    serde_json::from_value(Value::String(raw.to_owned())).unwrap_or(ProviderKind::OpenaiCompat)
}

fn kind_label(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Openai => "OpenAI",
        ProviderKind::Anthropic => "Anthropic",
        ProviderKind::AnthropicCompat => ui_text!("settings.providers.labels.label_3"),
        ProviderKind::Gemini => "Gemini",
        ProviderKind::Groq => "Groq",
        ProviderKind::Xai => "xAI",
        ProviderKind::OpenaiCompat => ui_text!("settings.providers.openai_2"),
        ProviderKind::Ollama => "Ollama",
        ProviderKind::ManagedLocal => ui_text!("settings.providers.local_llm"),
    }
}

fn parse_auth_mode(raw: Option<&Value>) -> AuthMode {
    raw.and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

pub(crate) use crate::components::provider_options::requires_api_key;
fn key_placeholder(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Anthropic => "sk-ant-...",
        ProviderKind::Gemini => "AIza...",
        ProviderKind::Groq => "gsk_...",
        ProviderKind::Xai => "xai-...",
        ProviderKind::Ollama | ProviderKind::OpenaiCompat => {
            ui_text!("settings.providers.key_placeholder.label")
        }
        _ => "sk-...",
    }
}

fn str_array(val: Option<&Value>) -> Vec<String> {
    val.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

fn pairs_from_value(val: Option<&Value>) -> Vec<NameValuePair> {
    val.and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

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
    let kind = parse_kind(&provider.kind);
    let auth = parse_auth_mode(provider.extra.get("authMode"));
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
    let last_connection = provider
        .extra
        .get("lastConnectionStatus")
        .and_then(Value::as_str);
    if last_connection == Some("verified")
        || (last_connection.is_none() && provider.extra.contains_key("lastFetchedAt"))
    {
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
