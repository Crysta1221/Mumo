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
    turn_config::{classify_provider_models, fetch_models_input, merged_provider_ids},
};

use crate::settings::{
    SettingsChange, SettingsEvent, SettingsView,
    parts::{
        back_button, empty_note, field_label, group_row, group_surface, input_shell, logo_tile,
        row_copy, section_heading, settings_group, settings_subpage, surface_border,
    },
};

#[derive(Clone, Copy)]
pub(crate) struct ProviderPreset {
    pub(crate) preset_id: &'static str,
    pub(crate) name: fn() -> &'static str,
    pub(crate) kind: ProviderKind,
    pub(crate) default_url: &'static str,
    pub(crate) default_auth_mode: AuthMode,
    pub(crate) description: fn() -> &'static str,
    pub(crate) is_gateway: bool,
}

impl ProviderPreset {
    pub(crate) fn existing(self, saved: &[ProviderFile]) -> Option<&ProviderFile> {
        if self.is_gateway || self.kind == ProviderKind::ManagedLocal {
            return None;
        }
        saved
            .iter()
            .find(|file| matches_preset(file, self.preset_id))
    }

    /// Check again at submission in case the chooser was opened before another save.
    pub(crate) fn resolve_id(
        store: &ProviderStore,
        preset_id: &str,
        editing_id: Option<String>,
    ) -> Result<String, String> {
        if let Some(id) = editing_id {
            return Ok(id);
        }
        if preset_id == "gateway" {
            return Ok(format!("gateway-{}", &Uuid::new_v4().to_string()[..8]));
        }
        let ids = store.list_ids().map_err(|err| {
            ui_fmt!(
                "settings.providers.save_provider_editor.save_error",
                err = err
            )
        })?;
        if ids.iter().any(|id| {
            id == preset_id
                || store
                    .load(id)
                    .is_ok_and(|file| matches_preset(&file, preset_id))
        }) {
            return Err(ui_text!("settings.providers.preset_choices.duplicate").into());
        }
        Ok(preset_id.to_owned())
    }
}

fn matches_preset(file: &ProviderFile, preset_id: &str) -> bool {
    file.extra
        .get("presetId")
        .and_then(Value::as_str)
        .unwrap_or(&file.id)
        == preset_id
}

/// Primary 3 connection options displayed as equal-sized cards in both Onboarding and Settings.
pub(crate) const PRIMARY_PRESETS: [ProviderPreset; 3] = [
    ProviderPreset {
        preset_id: "gemini",
        name: || "Gemini",
        kind: ProviderKind::Gemini,
        default_url: "https://generativelanguage.googleapis.com/v1beta",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.gemini_desc"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "chatgpt-oauth",
        name: || ui_text!("settings.providers.chatgpt_subscription"),
        kind: ProviderKind::Openai,
        default_url: OPENAI_OFFICIAL_BASE_URL,
        default_auth_mode: AuthMode::OAuth,
        description: || ui_text!("settings.providers.chatgpt_oauth_desc"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "mumo-local",
        name: || ui_text!("settings.providers.local_llm"),
        kind: ProviderKind::ManagedLocal,
        default_url: "",
        default_auth_mode: AuthMode::None,
        description: || ui_text!("settings.providers.local_llm_desc"),
        is_gateway: false,
    },
];

/// Additional connection methods placed under the compact "Other connection options" disclosure.
pub(crate) const OTHER_PRESETS: [ProviderPreset; 7] = [
    ProviderPreset {
        preset_id: "openai",
        name: || "OpenAI",
        kind: ProviderKind::Openai,
        default_url: OPENAI_OFFICIAL_BASE_URL,
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.openai_api"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "anthropic",
        name: || "Anthropic",
        kind: ProviderKind::Anthropic,
        default_url: "https://api.anthropic.com",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.api"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "groq",
        name: || "Groq",
        kind: ProviderKind::Groq,
        default_url: "https://api.groq.com/openai/v1",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.api_2"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "xai",
        name: || "xAI",
        kind: ProviderKind::Xai,
        default_url: "https://api.x.ai/v1",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.api_3"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "ollama",
        name: || "Ollama",
        kind: ProviderKind::Ollama,
        default_url: "http://localhost:11434",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.ollama_server"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "lmstudio",
        name: || "LM Studio",
        kind: ProviderKind::OpenaiCompat,
        default_url: "http://localhost:1234/v1",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.lm_studio_server"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "gateway",
        name: || ui_text!("settings.providers.custom"),
        kind: ProviderKind::OpenaiCompat,
        default_url: "",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.openai"),
        is_gateway: true,
    },
];

/// Official API key issuance link and concise step-by-step instructions shared by Onboarding and Settings.
#[derive(Clone, Copy)]
pub(crate) struct ApiKeyGuide {
    pub(crate) url: &'static str,
    pub(crate) create_label: fn() -> &'static str,
    pub(crate) service_name: &'static str,
    pub(crate) is_gemini: bool,
}

pub(crate) fn api_key_guide(kind: ProviderKind, preset_id: &str) -> Option<ApiKeyGuide> {
    if preset_id == "gateway" || preset_id == "chatgpt-oauth" || preset_id == "lmstudio" {
        return None;
    }
    match kind {
        ProviderKind::Gemini => Some(ApiKeyGuide {
            url: "https://aistudio.google.com/apikey",
            create_label: || ui_text!("settings.providers.api_key_guide.create_gemini"),
            service_name: "Google AI Studio",
            is_gemini: true,
        }),
        ProviderKind::Openai => Some(ApiKeyGuide {
            url: "https://platform.openai.com/api-keys",
            create_label: || ui_text!("settings.providers.api_key_guide.create_openai"),
            service_name: "OpenAI Platform",
            is_gemini: false,
        }),
        ProviderKind::Anthropic => Some(ApiKeyGuide {
            url: "https://platform.claude.com/keys/api-keys",
            create_label: || ui_text!("settings.providers.api_key_guide.create_anthropic"),
            service_name: "Anthropic Console",
            is_gemini: false,
        }),
        ProviderKind::Groq => Some(ApiKeyGuide {
            url: "https://console.groq.com/keys",
            create_label: || ui_text!("settings.providers.api_key_guide.create_groq"),
            service_name: "Groq Console",
            is_gemini: false,
        }),
        ProviderKind::Xai => Some(ApiKeyGuide {
            url: "https://console.x.ai/team/default/api-keys",
            create_label: || ui_text!("settings.providers.api_key_guide.create_xai"),
            service_name: "xAI Console",
            is_gemini: false,
        }),
        _ => None,
    }
}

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

pub(crate) fn require_models(
    result: mumo_core::byok::types::FetchModelsResult,
) -> Result<mumo_core::byok::types::FetchModelsResult, String> {
    if result.models.is_empty() {
        return Err(ui_text!("settings.models.models_page.model").to_owned());
    }
    Ok(result)
}

/// Strips internal BYOK classification prefixes before presenting error text in the UI.
pub(crate) fn format_byok_error(err: &str) -> String {
    ByokErrorKind::strip_prefix(err).to_owned()
}

type AuthOption = (AuthMode, &'static str, fn() -> &'static str);
type GatewayKindOption = (ProviderKind, fn() -> &'static str);

const AUTH_OPTIONS: [AuthOption; 7] = [
    (AuthMode::Default, "default", || {
        ui_text!("settings.providers.labels.label")
    }),
    (AuthMode::OAuth, "oauth", || {
        ui_text!("settings.providers.oauth_label")
    }),
    (AuthMode::Bearer, "bearer", || {
        ui_text!("settings.providers.labels.label_2")
    }),
    (AuthMode::XApiKey, "x_api_key", || {
        ui_text!("settings.providers.header")
    }),
    (AuthMode::ApiKey, "api_key", || {
        ui_text!("settings.providers.header_2")
    }),
    (AuthMode::CustomHeader, "custom_header", || {
        ui_text!("settings.providers.provider_editor_subpage.custom_header")
    }),
    (AuthMode::None, "none", || {
        ui_text!("settings.providers.auth")
    }),
];

const GATEWAY_KINDS: [GatewayKindOption; 4] = [
    (ProviderKind::OpenaiCompat, || {
        ui_text!("settings.providers.openai_2")
    }),
    (ProviderKind::AnthropicCompat, || {
        ui_text!("settings.providers.labels.label_3")
    }),
    (ProviderKind::Gemini, || "Gemini"),
    (ProviderKind::Ollama, || "Ollama"),
];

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

fn auth_mode_key(mode: AuthMode) -> &'static str {
    AUTH_OPTIONS
        .iter()
        .find(|(m, _, _)| *m == mode)
        .map_or("default", |(_, key, _)| *key)
}

fn parse_auth_mode(raw: Option<&Value>) -> AuthMode {
    raw.and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

pub(crate) fn requires_api_key(kind: ProviderKind, auth: AuthMode) -> bool {
    match auth {
        AuthMode::None | AuthMode::OAuth => false,
        AuthMode::Default => !matches!(
            kind,
            ProviderKind::Ollama | ProviderKind::OpenaiCompat | ProviderKind::ManagedLocal
        ),
        _ => true,
    }
}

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

pub(in crate::settings) struct PairInputRow {
    pub(in crate::settings) name: Entity<InputState>,
    pub(in crate::settings) value: Entity<InputState>,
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
    pub(in crate::settings) auth_mode: AuthMode,
    pub(in crate::settings) auth_header_name: Entity<InputState>,
    pub(in crate::settings) auth_header_prefix: Entity<InputState>,
    pub(in crate::settings) custom_headers: Vec<PairInputRow>,
    pub(in crate::settings) query_params: Vec<PairInputRow>,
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

impl SettingsView {
    pub(in crate::settings) fn refresh_key_presence(&mut self, cx: &mut Context<Self>) {
        let store = ProviderStore::new(&self.paths);
        let task = self.runtime.spawn(async move {
            let mut keys = HashMap::new();
            let mut oauth = HashMap::new();
            let mut reauth = HashMap::new();
            let mut failure = None;
            for id in store.list_ids().map_err(|err| err.to_string())? {
                let file = match store.load(&id) {
                    Ok(file) => file,
                    Err(err) => {
                        failure.get_or_insert_with(|| format!("{id}: {err}"));
                        continue;
                    }
                };
                if parse_auth_mode(file.extra.get("authMode")) == AuthMode::OAuth {
                    match get_oauth_status(&id) {
                        Ok(status) => {
                            oauth.insert(id.clone(), status.as_ref().is_some_and(|s| s.connected));
                            reauth.insert(id, status.as_ref().is_some_and(|s| s.needs_reauth));
                        }
                        Err(err) => {
                            failure.get_or_insert(err);
                        }
                    }
                } else {
                    match byok_has_api_key(id.clone()).await {
                        Ok(saved) => {
                            keys.insert(id, saved);
                        }
                        Err(err) => {
                            failure.get_or_insert(err);
                        }
                    }
                }
            }
            Ok::<_, String>((keys, oauth, reauth, failure))
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update(cx, |this, cx| {
                let failure = match result {
                    Ok((keys, oauth, reauth, failure)) => {
                        this.providers.has_key.extend(keys);
                        this.providers.oauth_connected.extend(oauth);
                        this.providers.oauth_reauth.extend(reauth);
                        failure
                    }
                    Err(err) => Some(err),
                };
                if let Some(err) = failure {
                    this.error(ui_fmt!("settings.providers.read_failed", err = err), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::settings) fn refresh_provider(
        &mut self,
        provider_id: &str,
        cx: &mut Context<Self>,
    ) {
        let store = ProviderStore::new(&self.paths);
        let file = match store.load(provider_id) {
            Ok(file) => file,
            Err(err) => {
                self.error(err.to_string(), cx);
                return;
            }
        };
        let Some(input) = fetch_models_input(&file) else {
            self.error(
                ui_text!("settings.providers.refresh_provider.connection_auth_error"),
                cx,
            );
            return;
        };

        if !self.providers.testing.insert(provider_id.to_owned()) {
            return;
        }
        if let Some(ed) = &mut self.providers.editor
            && ed.editing_id.as_deref() == Some(provider_id)
        {
            ed.set_busy(true, cx);
        }
        cx.notify();

        let id = provider_id.to_owned();
        let paths = Arc::new(self.paths.clone());
        let task = self
            .runtime
            .spawn(async move { byok_fetch_models(input).await });

        cx.spawn(async move |weak, cx| {
            let res = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                this.providers.testing.remove(&id);
                if let Some(ed) = &mut this.providers.editor
                    && ed.editing_id.as_deref() == Some(id.as_str())
                {
                    ed.set_busy(false, cx);
                }
                let store = ProviderStore::new(&paths);
                let mut current = file.clone();
                match res {
                    Ok(fetched) => {
                        let manual: Vec<Value> = current
                            .models
                            .into_iter()
                            .filter(|m| m["manual"] == true)
                            .collect();
                        let mut merged: Vec<Value> = fetched
                            .models
                            .into_iter()
                            .filter_map(|m| serde_json::to_value(m).ok())
                            .collect();
                        for m in manual {
                            let mid = m["id"].as_str().unwrap_or("");
                            if !merged.iter().any(|x| x["id"].as_str() == Some(mid)) {
                                merged.push(m);
                            }
                        }
                        if merged.is_empty() {
                            if let Some(ed) = &mut this.providers.editor
                                && ed.editing_id.as_deref() == Some(id.as_str())
                            {
                                ed.models_fetch_failed = true;
                            }
                            this.error(ui_text!("settings.models.models_page.model"), cx);
                            return;
                        }
                        current.models = merged;
                        current.extra.insert(
                            "lastFetchedAt".into(),
                            json!(
                                std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_millis() as u64)
                                    .unwrap_or(0)
                            ),
                        );
                        current
                            .extra
                            .insert("lastConnectionStatus".into(), json!("verified"));
                        let count = current.models.len();
                        if let Err(err) = store.save_if_current(&current, &file) {
                            this.error(
                                ui_fmt!(
                                    "settings.providers.save_provider_editor.save_error",
                                    err = err
                                ),
                                cx,
                            );
                            return;
                        }
                        this.sync_provider_editor(current);
                        if let Some(ed) = &mut this.providers.editor
                            && ed.editing_id.as_deref() == Some(id.as_str())
                        {
                            ed.models_fetch_failed = false;
                            ed.usage_limit_reached = false;
                        }
                        this.status(
                            ui_fmt!(
                                "settings.providers.refresh_provider.model_update_done",
                                count = count
                            ),
                            cx,
                        );
                        cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                    }
                    Err(err) => {
                        let kind = ByokErrorKind::classify(&err);
                        current
                            .extra
                            .insert("lastConnectionStatus".into(), json!("failed"));
                        if let Err(save_error) = store.save_if_current(&current, &file) {
                            this.error(
                                ui_fmt!(
                                    "settings.providers.save_provider_editor.save_error",
                                    err = save_error
                                ),
                                cx,
                            );
                            return;
                        }
                        this.sync_provider_editor(current);
                        if let Some(ed) = &mut this.providers.editor
                            && ed.editing_id.as_deref() == Some(id.as_str())
                        {
                            ed.models_fetch_failed = true;
                            ed.usage_limit_reached =
                                kind == ByokErrorKind::ChatGptUsageLimitReached;
                            if kind == ByokErrorKind::OAuthReauthRequired {
                                ed.oauth_status.connected = false;
                                ed.oauth_status.needs_reauth = true;
                                this.providers.oauth_connected.insert(id.clone(), false);
                                this.providers.oauth_reauth.insert(id.clone(), true);
                            }
                        }
                        this.error(format_byok_error(&err), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::settings) fn delete_provider_key(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.providers.editor.as_mut().filter(|editor| !editor.busy) else {
            return;
        };
        let Some(id) = editor.editing_id.clone() else {
            return;
        };
        let field = editor.key_input.clone();
        editor.set_busy(true, cx);
        let delete_id = id.clone();
        let task = self
            .runtime
            .spawn_blocking(move || byok_store_api_key(&delete_id, None));
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update(cx, |this, cx| {
                if let Some(editor) = this
                    .providers
                    .editor
                    .as_mut()
                    .filter(|editor| editor.key_input == field)
                {
                    editor.set_busy(false, cx);
                    editor.confirm_delete_key = false;
                    if result.is_ok() {
                        editor.key_saved = false;
                        editor.key_editing = false;
                        editor.original_key = None;
                    }
                }
                if let Err(err) = result {
                    this.error(format_byok_error(&err), cx);
                } else {
                    this.providers.has_key.insert(id.clone(), false);
                    this.invalidate_provider_speech(&id, cx);
                    cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                    this.status(
                        ui_text!("settings.providers.delete_provider_key.api_key_delete_done"),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn invalidate_provider_speech(&self, id: &str, cx: &mut Context<Self>) {
        if let Some(speech) = &self.speech {
            speech.update(cx, |ctrl, cx| {
                ctrl.gemini_providers
                    .retain(|conn| conn.gemini_provider_id.as_deref() != Some(id));
                cx.notify();
            });
        }
    }

    pub(in crate::settings) fn delete_provider(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.providers.editor.as_mut().filter(|ed| !ed.busy) else {
            return;
        };
        let Some(id) = editor.editing_id.clone() else {
            return;
        };
        let name = editor.name_input.read(cx).value().to_string();
        let field = editor.key_input.clone();
        editor.set_busy(true, cx);
        cx.notify();
        let store = ProviderStore::new(&self.paths);
        let settings = self.store.clone();
        let target = id.clone();
        let task = self.runtime.spawn_blocking(move || {
            store.delete_with_cleanup(&target, || {
                settings.patch_with_cleanup(
                    |settings| {
                        if let Some(ids) = settings
                            .extra
                            .get_mut("providerIds")
                            .and_then(Value::as_array_mut)
                        {
                            ids.retain(|entry| entry.as_str() != Some(&target));
                        }
                        if let Some(routes) = settings
                            .extra
                            .get_mut("ttsRoutes")
                            .and_then(Value::as_object_mut)
                        {
                            let connection = format!("byok-{target}");
                            routes.retain(|_, route| route["connectionId"] != connection);
                        }
                    },
                    || {
                        byok_store_api_key(&target, None).map_err(std::io::Error::other)?;
                        delete_oauth_credentials(&target).map_err(std::io::Error::other)?;
                        Ok(())
                    },
                )
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = task
                .await
                .unwrap_or_else(|err| Err(std::io::Error::other(err)));
            let _ = weak.update(cx, |this, cx| {
                let same_editor = this
                    .providers
                    .editor
                    .as_ref()
                    .is_some_and(|ed| ed.key_input == field);
                this.invalidate_provider_speech(&id, cx);
                cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                if let Err(err) = result {
                    if let Some(ed) = this.providers.editor.as_mut().filter(|_| same_editor) {
                        ed.set_busy(false, cx);
                        ed.confirm_delete_provider = false;
                    }
                    this.refresh_key_presence(cx);
                    this.error(
                        ui_fmt!("settings.providers.delete_provider.failed", err = err),
                        cx,
                    );
                    return;
                }
                this.providers.has_key.remove(&id);
                this.providers.oauth_connected.remove(&id);
                this.providers.oauth_reauth.remove(&id);
                if same_editor {
                    this.providers.editor = None;
                }
                this.status(
                    ui_fmt!(
                        "settings.providers.delete_provider.delete_done",
                        name = name
                    ),
                    cx,
                );
            });
        })
        .detach();
    }

    fn sync_provider_editor(&mut self, file: ProviderFile) {
        if let Some(ed) = &mut self.providers.editor
            && ed.editing_id.as_deref() == Some(file.id.as_str())
        {
            ed.saved_provider = Some(Arc::new(file));
            ed.model_catalog.get_mut().take();
        }
    }

    pub(super) fn toggle_provider_enabled(
        &mut self,
        id: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let store = ProviderStore::new(&self.paths);
        let result = store.load(id).and_then(|mut file| {
            let previous = file.clone();
            file.enabled = enabled;
            store.save_if_current(&file, &previous)?;
            Ok(file)
        });
        match result {
            Ok(file) => {
                self.sync_provider_editor(file);
                cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                cx.notify();
            }
            Err(err) => self.error(
                ui_fmt!(
                    "settings.providers.save_provider_editor.save_error",
                    err = err
                ),
                cx,
            ),
        }
    }

    pub(in crate::settings) fn dismiss_provider_confirmation(&mut self) -> bool {
        if std::mem::take(&mut self.providers.chatgpt_welcome) {
            return true;
        }
        let Some(editor) = self.providers.editor.as_mut().filter(|editor| {
            editor.confirm_delete_provider
                || editor.confirm_delete_key
                || editor.deleting_model.is_some()
        }) else {
            return false;
        };
        if !editor.busy {
            editor.confirm_delete_provider = false;
            editor.confirm_delete_key = false;
            editor.deleting_model = None;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_presets_are_independent_of_names_status_and_api_kind() {
        let mut saved = ProviderFile::new(
            "chatgpt-oauth-12345678".into(),
            "Personal".into(),
            "openai".into(),
            String::new(),
        );
        saved.enabled = false;
        saved
            .extra
            .insert("presetId".into(), json!("chatgpt-oauth"));
        let files = [saved];
        let chatgpt = PRIMARY_PRESETS[1];
        let openai = OTHER_PRESETS[0];
        assert_eq!(chatgpt.existing(&files), Some(&files[0]));
        assert!(openai.existing(&files).is_none());
        assert!(chatgpt.existing(&[]).is_none());
    }

    #[test]
    fn new_connections_check_stored_presets_but_gateways_get_distinct_ids() {
        let root = std::env::temp_dir().join(format!("mumo-preset-{}", Uuid::new_v4()));
        let store = ProviderStore::new(&AppPaths::new(root.clone(), root.clone()));
        let mut saved = ProviderFile::new(
            "openai-12345678".into(),
            "Renamed".into(),
            "openai".into(),
            String::new(),
        );
        saved.extra.insert("presetId".into(), json!("openai"));
        store.save(&saved).unwrap();
        assert!(ProviderPreset::resolve_id(&store, "openai", None).is_err());
        assert_eq!(
            ProviderPreset::resolve_id(&store, "chatgpt-oauth", None).unwrap(),
            "chatgpt-oauth"
        );
        let gateway = ProviderPreset::resolve_id(&store, "gateway", None).unwrap();
        saved.id = gateway.clone();
        saved.extra.insert("presetId".into(), json!("gateway"));
        store.save(&saved).unwrap();
        let next = ProviderPreset::resolve_id(&store, "gateway", None).unwrap();
        assert_ne!(gateway, next);
        assert_eq!(
            ProviderPreset::resolve_id(&store, "gateway", Some(gateway.clone())).unwrap(),
            gateway
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_gateway_and_local_models_remain_addable() {
        for preset in PRIMARY_PRESETS.into_iter().chain(OTHER_PRESETS) {
            let file = ProviderFile::new(
                preset.preset_id.into(),
                "Renamed".into(),
                String::new(),
                String::new(),
            );
            assert_eq!(
                preset.existing(&[file]).is_none(),
                matches!(preset.preset_id, "gateway" | "mumo-local"),
                "{}",
                preset.preset_id,
            );
        }
    }

    #[test]
    fn chatgpt_welcome_is_shown_only_once() {
        let mut settings = SettingsFile::default();
        assert!(mark_chatgpt_welcome(&mut settings));
        assert!(!mark_chatgpt_welcome(&mut settings));
    }

    #[test]
    fn empty_discovery_is_not_a_ready_connection() {
        let result = mumo_core::byok::types::FetchModelsResult {
            models: Vec::new(),
            latency_ms: 0,
        };
        assert!(require_models(result).is_err());
    }

    #[test]
    fn primary_presets_contain_exact_three_main_options() {
        let ids: Vec<&str> = PRIMARY_PRESETS.iter().map(|p| p.preset_id).collect();
        assert_eq!(ids, vec!["gemini", "chatgpt-oauth", "mumo-local"]);
        assert_eq!(PRIMARY_PRESETS[1].default_auth_mode, AuthMode::OAuth);
        assert_eq!(PRIMARY_PRESETS[1].default_url, OPENAI_OFFICIAL_BASE_URL);
        assert_eq!(PRIMARY_PRESETS[2].kind, ProviderKind::ManagedLocal);
    }

    #[test]
    fn other_presets_keep_ollama_lmstudio_and_gateway_accessible() {
        let ids: Vec<&str> = OTHER_PRESETS.iter().map(|p| p.preset_id).collect();
        assert!(ids.contains(&"openai"));
        assert!(ids.contains(&"anthropic"));
        assert!(ids.contains(&"ollama"));
        assert!(ids.contains(&"lmstudio"));
        assert!(ids.contains(&"gateway"));
    }

    #[test]
    fn api_key_guide_exposes_official_gemini_and_hides_for_oauth_and_gateway() {
        let gemini = api_key_guide(ProviderKind::Gemini, "gemini").expect("gemini guide");
        assert_eq!(gemini.url, "https://aistudio.google.com/apikey");
        assert!(gemini.is_gemini);

        assert!(api_key_guide(ProviderKind::Openai, "openai").is_some());
        assert!(api_key_guide(ProviderKind::Anthropic, "anthropic").is_some());
        assert!(api_key_guide(ProviderKind::Openai, "chatgpt-oauth").is_none());
        assert!(api_key_guide(ProviderKind::OpenaiCompat, "gateway").is_none());
        assert!(api_key_guide(ProviderKind::Ollama, "ollama").is_none());
    }

    #[test]
    fn format_byok_error_strips_internal_prefixes() {
        assert_eq!(
            format_byok_error("MUMO_CHATGPT_USAGE_LIMIT:上限に達しました"),
            "上限に達しました"
        );
        assert_eq!(
            format_byok_error("MUMO_OAUTH_REAUTH:再認証が必要です"),
            "再認証が必要です"
        );
        assert_eq!(format_byok_error("plain error"), "plain error");
    }

    #[test]
    fn provider_status_distinguishes_oauth_reauth_from_not_connected() {
        let mut provider = ProviderFile::new(
            "chatgpt-oauth".into(),
            "ChatGPT".into(),
            "openai".into(),
            OPENAI_OFFICIAL_BASE_URL.into(),
        );
        provider.extra.insert("authMode".into(), json!("oauth"));

        let mut state = ProvidersState::new();
        state.oauth_connected.insert("chatgpt-oauth".into(), false);
        state.oauth_reauth.insert("chatgpt-oauth".into(), true);
        let (reauth_text, _) = provider_status(&provider, &state);
        assert_eq!(
            reauth_text,
            ui_text!("settings.providers.provider_status.oauth_reauth_required")
        );

        state.oauth_reauth.insert("chatgpt-oauth".into(), false);
        let (not_signed_text, _) = provider_status(&provider, &state);
        assert_eq!(
            not_signed_text,
            ui_text!("settings.providers.provider_status.oauth_required")
        );
    }
}
