use crate::components::dialog::confirm_delete_dialog;

mod editor;
pub(in crate::settings) mod local_models;
mod models;
mod page;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, Focusable as _, FontWeight, InteractiveElement,
    IntoElement, ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Window,
    base::input::{Input, InputEvent, InputState},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    byok::{
        keys::{byok_has_api_key, byok_read_api_key, byok_store_api_key},
        models::{byok_fetch_models, byok_test_connection},
        types::{AuthMode, FetchModelsInput, NameValuePair, ProviderKind},
    },
    storage::{ProviderFile, ProviderStore, SettingsFile},
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    assets::{PhosphorIcon as I, icon, spinning_svg},
    components::{
        ButtonSize, ButtonVariant, SelectOption, mumo_button, mumo_icon_button, mumo_select,
        mumo_switch, with_tooltip,
    },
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
pub(in crate::settings) struct ProviderPreset {
    pub(in crate::settings) preset_id: &'static str,
    pub(in crate::settings) name: fn() -> &'static str,
    pub(in crate::settings) kind: ProviderKind,
    pub(in crate::settings) default_url: &'static str,
    pub(in crate::settings) description: fn() -> &'static str,
    pub(in crate::settings) is_gateway: bool,
}

const PRESETS: [ProviderPreset; 9] = [
    ProviderPreset {
        preset_id: "openai",
        name: || "OpenAI",
        kind: ProviderKind::Openai,
        default_url: "https://api.openai.com/v1",
        description: || ui_text!("settings.providers.openai_api"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "anthropic",
        name: || "Anthropic",
        kind: ProviderKind::Anthropic,
        default_url: "https://api.anthropic.com",
        description: || ui_text!("settings.providers.api"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "gemini",
        name: || "Gemini",
        kind: ProviderKind::Gemini,
        default_url: "https://generativelanguage.googleapis.com/v1beta",
        description: || "Google Gemini API (Google AI Studio)",
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "groq",
        name: || "Groq",
        kind: ProviderKind::Groq,
        default_url: "https://api.groq.com/openai/v1",
        description: || ui_text!("settings.providers.api_2"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "xai",
        name: || "xAI",
        kind: ProviderKind::Xai,
        default_url: "https://api.x.ai/v1",
        description: || ui_text!("settings.providers.api_3"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "gateway",
        name: || ui_text!("settings.providers.custom"),
        kind: ProviderKind::OpenaiCompat,
        default_url: "",
        description: || ui_text!("settings.providers.openai"),
        is_gateway: true,
    },
    ProviderPreset {
        preset_id: "ollama",
        name: || "Ollama",
        kind: ProviderKind::Ollama,
        default_url: "http://localhost:11434",
        description: || ui_text!("settings.providers.ollama_server"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "lmstudio",
        name: || "LM Studio",
        kind: ProviderKind::OpenaiCompat,
        default_url: "http://localhost:1234/v1",
        description: || ui_text!("settings.providers.lm_studio_server"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "mumo-local",
        name: || ui_text!("settings.providers.local_llm"),
        kind: ProviderKind::ManagedLocal,
        default_url: "",
        description: || ui_text!("settings.providers.local_models_subpage.model_add"),
        is_gateway: false,
    },
];

const AUTH_OPTIONS: [(AuthMode, &str, fn() -> &'static str); 6] = [
    (
        AuthMode::Default,
        "default",
        || ui_text!("settings.providers.labels.label"),
    ),
    (
        AuthMode::Bearer,
        "bearer",
        || ui_text!("settings.providers.labels.label_2"),
    ),
    (
        AuthMode::XApiKey,
        "x_api_key",
        || ui_text!("settings.providers.header"),
    ),
    (
        AuthMode::ApiKey,
        "api_key",
        || ui_text!("settings.providers.header_2"),
    ),
    (
        AuthMode::CustomHeader,
        "custom_header",
        || ui_text!("settings.providers.provider_editor_subpage.custom_header"),
    ),
    (AuthMode::None, "none", || ui_text!("settings.providers.auth")),
];

const GATEWAY_KINDS: [(ProviderKind, fn() -> &'static str); 4] = [
    (
        ProviderKind::OpenaiCompat,
        || ui_text!("settings.providers.openai_2"),
    ),
    (
        ProviderKind::AnthropicCompat,
        || ui_text!("settings.providers.labels.label_3"),
    ),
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

fn requires_api_key(kind: ProviderKind, auth: AuthMode) -> bool {
    match auth {
        AuthMode::None => false,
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
    pub(in crate::settings) key_input: Entity<InputState>,
    pub(in crate::settings) auth_mode: AuthMode,
    pub(in crate::settings) auth_header_name: Entity<InputState>,
    pub(in crate::settings) auth_header_prefix: Entity<InputState>,
    pub(in crate::settings) custom_headers: Vec<PairInputRow>,
    pub(in crate::settings) query_params: Vec<PairInputRow>,
    pub(in crate::settings) advanced_open: bool,
    pub(in crate::settings) reveal_key: bool,
    pub(in crate::settings) key_saved: bool,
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
    pub(in crate::settings) choosing_preset: bool,
    preset_scroll: ScrollHandle,
    pub(in crate::settings) has_key: HashMap<String, bool>,
    pub(in crate::settings) testing: HashSet<String>,
    pub(in crate::settings) editor: Option<ProviderEditorState>,
}

impl ProvidersState {
    pub(in crate::settings) fn new() -> Self {
        Self {
            choosing_preset: false,
            preset_scroll: ScrollHandle::new(),
            has_key: HashMap::new(),
            testing: HashSet::new(),
            editor: None,
        }
    }
}

#[derive(Clone, Copy)]
enum StatusTone {
    Muted,
    Good,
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
            ui_fmt!("settings.providers.provider_status.connection_model",
                provider.models.len()
            ),
            StatusTone::Good,
        );
    }
    (
        ui_fmt!("settings.providers.model_count",
            provider.models.len()
        ),
        StatusTone::Muted,
    )
}

impl SettingsView {
    pub(in crate::settings) fn refresh_key_presence(&mut self, cx: &mut Context<Self>) {
        let store = ProviderStore::new(&self.paths);
        let settings = self.store.snapshot();
        let ids = merged_provider_ids(&store, &settings);
        let task = self.runtime.spawn(async move {
            let mut out = HashMap::new();
            for id in ids {
                if let Ok(saved) = byok_has_api_key(id.clone()).await {
                    out.insert(id, saved);
                }
            }
            out
        });
        cx.spawn(async move |weak, cx| {
            if let Ok(map) = task.await {
                let _ = weak.update(cx, |this, cx| {
                    this.providers.has_key = map;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(in crate::settings) fn refresh_provider(
        &mut self,
        provider_id: &str,
        cx: &mut Context<Self>,
    ) {
        let store = ProviderStore::new(&self.paths);
        let Ok(file) = store.load(provider_id) else {
            return;
        };
        let Some(input) = fetch_models_input(&file) else {
            self.error(
                ui_text!("settings.providers.refresh_provider.connection_auth_error"),
                cx,
            );
            return;
        };

        self.providers.testing.insert(provider_id.to_owned());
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
                let store = ProviderStore::new(&paths);
                let Ok(mut current) = store.load(&id) else {
                    cx.notify();
                    return;
                };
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
                        if store.save(&current).is_ok() {
                            this.sync_provider_editor(current);
                        }
                        this.status(
                            ui_fmt!("settings.providers.refresh_provider.model_update_done",
                                count = count
                            ),
                            cx,
                        );
                        cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                    }
                    Err(err) => {
                        current
                            .extra
                            .insert("lastConnectionStatus".into(), json!("failed"));
                        if store.save(&current).is_ok() {
                            this.sync_provider_editor(current);
                        }
                        this.error(err, cx);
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
        editor.busy = true;
        let field = editor.key_input.clone();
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
                    editor.busy = false;
                    editor.confirm_delete_key = false;
                    if result.is_ok() {
                        editor.key_saved = false;
                        editor.key_editing = false;
                        editor.original_key = None;
                    }
                }
                if let Err(err) = result {
                    this.error(err, cx);
                } else {
                    this.providers.has_key.insert(id, false);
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

    pub(in crate::settings) fn delete_provider(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self
            .providers
            .editor
            .as_ref()
            .and_then(|ed| ed.editing_id.clone())
        else {
            return;
        };
        let store = ProviderStore::new(&self.paths);
        let name = store.load(&id).map_or_else(|_| id.clone(), |p| p.name);
        let _ = store.delete(&id);
        let del_key_id = id.clone();
        self.runtime.spawn_blocking(move || {
            let _ = byok_store_api_key(&del_key_id, None);
        });
        let rem_id = id.clone();
        self.change(
            SettingsChange::Providers,
            move |settings| {
                let mut ids = str_array(settings.extra.get("providerIds"));
                ids.retain(|entry| entry != &rem_id);
                settings.extra.insert("providerIds".into(), json!(ids));
            },
            cx,
        );
        self.providers.has_key.remove(&id);
        self.providers.editor = None;
        self.status(
            ui_fmt!("settings.providers.delete_provider.delete_done",
                name = name
            ),
            cx,
        );
        cx.notify();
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
        if let Ok(mut file) = store.load(id) {
            file.enabled = enabled;
            if store.save(&file).is_ok() {
                self.sync_provider_editor(file);
                cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                cx.notify();
            }
        }
    }

    pub(in crate::settings) fn provider_confirmation(
        &self,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self.providers.editor.as_ref()?;
        let p = self.palette;
        let scheme = self.scheme;
        let busy = editor.busy;
        if editor.confirm_delete_provider {
            Some(confirm_delete_dialog(
                "provider-del-confirm",
                true,
                ui_text!("settings.providers.provider_confirmation.provider_delete"),
                ui_text!("settings.providers.provider_confirmation.api_connection_settings_save"),
                ui_text!("common.delete"),
                busy,
                &p,
                scheme,
                cx.listener(|this, _, _, cx| {
                    if let Some(editor) = &mut this.providers.editor {
                        editor.confirm_delete_provider = false;
                        cx.notify();
                    }
                }),
                cx.listener(|this, _, _, cx| this.delete_provider(cx)),
            ))
        } else if editor.confirm_delete_key {
            Some(confirm_delete_dialog(
                "provider-key-del-confirm",
                true,
                ui_text!("settings.providers.provider_confirmation.api_key_delete"),
                ui_text!("settings.providers.provider_confirmation.api_key_delete_2"),
                ui_text!("common.delete"),
                busy,
                &p,
                scheme,
                cx.listener(|this, _, _, cx| {
                    if let Some(editor) = &mut this.providers.editor {
                        editor.confirm_delete_key = false;
                        cx.notify();
                    }
                }),
                cx.listener(|this, _, _, cx| this.delete_provider_key(cx)),
            ))
        } else {
            let mid = editor.deleting_model.clone()?;
            let mid_confirm = mid.clone();
            let pid_confirm = editor.editing_id.clone()?;
            Some(confirm_delete_dialog(
                "provider-model-del-confirm",
                true,
                ui_text!("settings.providers.provider_confirmation.model_delete"),
                ui_fmt!("settings.providers.provider_confirmation.add_delete",
                    mid = mid
                ),
                ui_text!("common.delete"),
                busy,
                &p,
                scheme,
                cx.listener(|this, _, _, cx| {
                    if let Some(editor) = &mut this.providers.editor {
                        editor.deleting_model = None;
                        cx.notify();
                    }
                }),
                cx.listener(move |this, _, _, cx| {
                    this.remove_manual_model(&pid_confirm, &mid_confirm, cx);
                }),
            ))
        }
    }

    pub(in crate::settings) fn dismiss_provider_confirmation(&mut self) -> bool {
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
