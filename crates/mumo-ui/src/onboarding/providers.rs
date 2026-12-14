mod fields;
mod oauth;
mod view;

use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, Focusable as _, FontWeight,
    InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Window,
    base::input::{Input, InputEvent, InputState},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    byok::{
        keys::byok_store_api_key,
        managed_local::{self, InstalledModel, PRIMARY_LOCAL_MODEL_REPO, Progress, Repository},
        models::{byok_fetch_models, byok_test_connection},
        oauth::{OAuthStatus, sign_out_chatgpt_oauth, start_chatgpt_oauth},
        types::{
            AuthMode, ByokErrorKind, FetchModelsInput, NameValuePair, OPENAI_OFFICIAL_BASE_URL,
            ProviderKind,
        },
    },
    storage::{ProviderFile, ProviderStore},
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::button::row_button,
    components::{
        ButtonSize, ButtonVariant, SelectOption, mumo_button, mumo_select, reveal::reveal_lazy,
    },
    motion::{hover_bg, rgba_alpha},
    settings::{
        LocalDownloadProgress, LocalPickerCallbacks, OTHER_PRESETS, PRIMARY_PRESETS,
        ProviderPreset, RECOMMENDED_LOCAL_MODELS, SettingsChange, api_key_guide, format_byok_error,
        mark_chatgpt_welcome,
        parts::{
            SETTINGS_CARD_RADIUS, field_label, group_row, group_surface, input_shell, logo_tile,
            row_copy, surface_border,
        },
        preferred_variant_file, render_api_key_guide, render_chatgpt_sign_in_button,
        render_chatgpt_usage_banner, render_chatgpt_welcome, render_download_progress,
        render_repository_picker, require_models, requires_api_key,
    },
    turn_config::{fetch_models_input, local_model_label},
};

use super::{OnboardingView, Step};

type AuthOption = (AuthMode, &'static str, fn() -> &'static str);
type GatewayKindOption = (ProviderKind, fn() -> &'static str);

const AUTH_OPTIONS: [AuthOption; 6] = [
    (AuthMode::Default, "default", || {
        ui_text!("settings.providers.labels.label")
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

fn auth_mode_key(mode: AuthMode) -> &'static str {
    AUTH_OPTIONS
        .iter()
        .find(|(m, _, _)| *m == mode)
        .map_or("default", |(_, key, _)| *key)
}

fn kind_key(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::OpenaiCompat => "openai_compat",
        ProviderKind::AnthropicCompat => "anthropic_compat",
        ProviderKind::Gemini => "gemini",
        ProviderKind::Ollama => "ollama",
        _ => "openai_compat",
    }
}

pub(super) struct PairInputRow {
    pub(super) name: Entity<InputState>,
    pub(super) value: Entity<InputState>,
}

pub(super) struct OnboardingProviderEditor {
    pub(super) preset_id: String,
    pub(super) preset_name: String,
    pub(super) is_gateway: bool,
    pub(super) kind: ProviderKind,
    pub(super) name_input: Entity<InputState>,
    pub(super) url_input: Entity<InputState>,
    pub(super) key_input: crate::components::SecretInput,
    pub(super) auth_mode: AuthMode,
    pub(super) auth_header_name: Entity<InputState>,
    pub(super) auth_header_prefix: Entity<InputState>,
    pub(super) custom_headers: Vec<PairInputRow>,
    pub(super) query_params: Vec<PairInputRow>,
    pub(super) advanced_open: bool,
    pub(super) key_guide_open: bool,
    pub(super) testing: bool,
    pub(super) saving: bool,
    pub(super) key_saved: bool,
    pub(super) oauth_status: OAuthStatus,
    pub(super) oauth_signing_in: bool,
    pub(super) models_fetch_failed: bool,
    pub(super) usage_limit_reached: bool,
    pub(super) saved_provider_id: Option<String>,
}

impl OnboardingProviderEditor {
    pub(super) fn is_busy(&self) -> bool {
        self.testing || self.saving || self.oauth_signing_in
    }

    pub(super) fn is_chatgpt_oauth(&self) -> bool {
        self.auth_mode == AuthMode::OAuth && !self.is_gateway
    }

    fn is_local_server(&self) -> bool {
        self.preset_id == "ollama" || self.preset_id == "lmstudio"
    }

    pub(super) fn set_inputs_disabled(&self, disabled: bool, cx: &mut Context<OnboardingView>) {
        for input in [
            &self.name_input,
            &self.url_input,
            self.key_input.field(),
            &self.auth_header_name,
            &self.auth_header_prefix,
        ] {
            input.update(cx, |state, cx| state.set_disabled(disabled, cx));
        }
        for row in self.custom_headers.iter().chain(self.query_params.iter()) {
            row.name
                .update(cx, |state, cx| state.set_disabled(disabled, cx));
            row.value
                .update(cx, |state, cx| state.set_disabled(disabled, cx));
        }
    }
}

pub(super) struct OnboardingLocalSetup {
    pub(super) repo_input: Entity<InputState>,
    pub(super) installed: Vec<InstalledModel>,
    pub(super) repository: Option<Repository>,
    pub(super) selected_variant: Option<String>,
    pub(super) variant_picker_open: bool,
    custom_repo_open: bool,
    pub(super) inspecting: bool,
    pub(super) downloading: Option<LocalDownloadProgress>,
}

impl OnboardingLocalSetup {
    pub(super) fn is_busy(&self) -> bool {
        self.inspecting || self.downloading.is_some()
    }

    fn set_inputs_disabled(&self, disabled: bool, cx: &mut Context<OnboardingView>) {
        self.repo_input
            .update(cx, |state, cx| state.set_disabled(disabled, cx));
    }
}

enum OnboardingSaveOutcome {
    Success {
        display_name: String,
    },
    FailedAtSave(String),
    FailedAtModelFetch {
        provider_id: String,
        key_saved: bool,
        err: String,
        usage_limit: bool,
    },
}

enum OnboardingOAuthOutcome {
    Success {
        provider_id: String,
        status: OAuthStatus,
    },
    SignedInModelFetchFailed {
        provider_id: String,
        status: OAuthStatus,
        err: String,
        usage_limit: bool,
    },
    Failed(String),
}

fn collect_pairs(rows: &[PairInputRow], cx: &App) -> Vec<NameValuePair> {
    rows.iter()
        .filter_map(|row| {
            let name = row.name.read(cx).value().trim().to_owned();
            if name.is_empty() {
                return None;
            }
            Some(NameValuePair {
                name,
                value: row.value.read(cx).value().trim().to_owned(),
            })
        })
        .collect()
}

fn preset_is_ready(provider: &ProviderFile) -> bool {
    provider.enabled
        && !provider.models.is_empty()
        && provider
            .extra
            .get("lastConnectionStatus")
            .and_then(Value::as_str)
            != Some("failed")
}

fn register_provider_id(settings: &mut mumo_core::storage::SettingsFile, provider_id: &str) {
    let mut ids: Vec<String> = settings
        .extra
        .get("providerIds")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    if !ids.iter().any(|x| x == provider_id) {
        ids.push(provider_id.to_owned());
        settings.extra.insert("providerIds".into(), json!(ids));
    }
}

impl OnboardingView {
    pub(super) fn chatgpt_welcome_dialog(&self, cx: &Context<Self>) -> Option<AnyElement> {
        self.chatgpt_welcome.then(|| {
            render_chatgpt_welcome(
                &self.palette,
                self.scheme,
                cx.listener(|this, _, _, cx| {
                    this.chatgpt_welcome = false;
                    cx.notify();
                }),
            )
        })
    }

    pub(super) fn refresh_chatgpt_connection(&mut self) {
        let saved = super::list_providers(&self.paths);
        self.chatgpt_connected = PRIMARY_PRESETS
            .iter()
            .find(|preset| preset.default_auth_mode == AuthMode::OAuth)
            .and_then(|preset| preset.existing(&saved))
            .and_then(|provider| {
                mumo_core::byok::oauth::oauth_status(&provider.id)
                    .ok()
                    .flatten()
            })
            .is_some_and(|status| status.connected && !status.needs_reauth);
    }

    pub(super) fn open_preset_editor(
        &mut self,
        preset: ProviderPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if preset.kind == ProviderKind::ManagedLocal {
            self.open_local_setup(window, cx);
            return;
        }
        let saved = super::list_providers(&self.paths);
        let existing = preset.existing(&saved);
        if existing.is_some_and(preset_is_ready) && preset.default_auth_mode != AuthMode::OAuth {
            return;
        }
        let preset_name = (preset.name)().to_owned();
        let name = existing.map_or(&preset_name, |file| &file.name);
        let url = existing.map_or(preset.default_url, |file| file.base_url.as_str());
        let name_input = cx.new(|cx| InputState::new(window, cx).default_value(name.clone()));
        let url_input = cx.new(|cx| InputState::new(window, cx).default_value(url.to_owned()));
        let key_input = crate::components::SecretInput::new("", window, cx);
        let auth_header_name = cx.new(|cx| InputState::new(window, cx).placeholder("X-API-Key"));
        let auth_header_prefix = cx.new(|cx| {
            InputState::new(window, cx).placeholder(ui_text!(
                "settings.providers.open_provider_editor.placeholder"
            ))
        });

        let is_local_server = preset.preset_id == "ollama" || preset.preset_id == "lmstudio";
        if preset.is_gateway {
            name_input.focus_handle(cx).focus(window, cx);
        } else if is_local_server {
            url_input.focus_handle(cx).focus(window, cx);
        } else if !matches!(preset.default_auth_mode, AuthMode::None | AuthMode::OAuth) {
            key_input.field().focus_handle(cx).focus(window, cx);
        }

        let saved_provider_id = existing.map(|file| file.id.clone());
        let mut oauth_status = OAuthStatus::default();
        let mut models_fetch_failed = false;
        if preset.default_auth_mode == AuthMode::OAuth
            && let Some(existing) = existing
        {
            models_fetch_failed = existing.models.is_empty()
                || existing
                    .extra
                    .get("lastConnectionStatus")
                    .and_then(Value::as_str)
                    == Some("failed");
            if let Ok(Some(status)) = mumo_core::byok::oauth::oauth_status(&existing.id) {
                oauth_status = status;
            }
        }

        self.editor = Some(OnboardingProviderEditor {
            preset_id: preset.preset_id.to_owned(),
            preset_name,
            is_gateway: preset.is_gateway,
            kind: preset.kind,
            name_input,
            url_input,
            key_input,
            auth_mode: preset.default_auth_mode,
            auth_header_name,
            auth_header_prefix,
            custom_headers: Vec::new(),
            query_params: Vec::new(),
            advanced_open: false,
            key_guide_open: false,
            testing: false,
            saving: false,
            key_saved: false,
            oauth_status,
            oauth_signing_in: false,
            models_fetch_failed,
            usage_limit_reached: false,
            saved_provider_id,
        });
        cx.notify();
    }

    pub(super) fn open_local_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let repo_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(ui_text!("settings.providers.new.placeholder"))
                .default_value(PRIMARY_LOCAL_MODEL_REPO)
        });
        cx.subscribe_in(
            &repo_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && !state.read(cx).is_composing()
                {
                    this.inspect_onboarding_local_repo(cx);
                }
            },
        )
        .detach();
        let installed = managed_local::local_models_list(&self.paths).unwrap_or_default();
        self.local_setup = Some(OnboardingLocalSetup {
            repo_input,
            installed,
            repository: None,
            selected_variant: None,
            variant_picker_open: false,
            custom_repo_open: false,
            inspecting: false,
            downloading: None,
        });
        // Immediately inspect the primary PLaMo 3 Translate 0.8B candidate so the user can review
        // quantization (Q4_K_M), total size, and terms without extra clicks.
        self.inspect_onboarding_local_repo(cx);
    }

    fn inspect_onboarding_local_repo(&mut self, cx: &mut Context<Self>) {
        let Some(local) = &mut self.local_setup else {
            return;
        };
        if local.is_busy() {
            return;
        }
        let repo = local.repo_input.read(cx).value().trim().to_owned();
        if repo.is_empty() {
            self.show_error(
                ui_text!("settings.providers.inspect_local_repo.input_required"),
                cx,
            );
            return;
        }
        local.inspecting = true;
        local.repository = None;
        local.selected_variant = None;
        local.variant_picker_open = false;
        if let Some(local) = &self.local_setup {
            local.set_inputs_disabled(true, cx);
        }
        cx.notify();

        let task = self
            .runtime
            .spawn(async move { managed_local::local_model_variants(repo).await });
        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                let mut reenable = false;
                if let Some(local) = &mut this.local_setup {
                    local.inspecting = false;
                    reenable = !local.is_busy();
                    match result {
                        Ok(repository) => {
                            local.selected_variant = preferred_variant_file(&repository.variants);
                            local.variant_picker_open = false;
                            local.repository = Some(repository);
                        }
                        Err(err) => this.show_error(err, cx),
                    }
                }
                if reenable && let Some(local) = &this.local_setup {
                    local.set_inputs_disabled(false, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_onboarding_local_download(&mut self, cx: &mut Context<Self>) {
        let Some(local) = &mut self.local_setup else {
            return;
        };
        if local.is_busy() {
            return;
        }
        let Some((repo_id, revision)) = local
            .repository
            .as_ref()
            .map(|r| (r.repo.clone(), r.revision.clone()))
        else {
            return;
        };
        let Some(file) = local.selected_variant.clone() else {
            return;
        };

        let id = Uuid::new_v4();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Progress>();
        local.variant_picker_open = false;
        local.downloading = Some(LocalDownloadProgress::new(id, file.clone()));
        if let Some(local) = &self.local_setup {
            local.set_inputs_disabled(true, cx);
        }
        cx.notify();

        let paths = Arc::new(self.paths.clone());
        let file_name = file.clone();
        let task = self.runtime.spawn(async move {
            managed_local::local_model_install(&paths, id, repo_id, revision, file_name, tx).await
        });

        cx.spawn(async move |weak, cx| {
            while let Some(progress) = rx.recv().await {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(local) = &mut this.local_setup
                        && let Some(active) = &mut local.downloading
                    {
                        active.apply(progress);
                        cx.notify();
                    }
                });
            }
            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                let paths = this.paths.clone();
                match result {
                    Ok(Some(installed)) => {
                        let label = local_model_label(&installed.file);
                        if let Some(local) = &mut this.local_setup {
                            local.downloading = None;
                            local.repository = None;
                            local.selected_variant = None;
                            local.variant_picker_open = false;
                            local.installed =
                                managed_local::local_models_list(&paths).unwrap_or_default();
                        }
                        if let Some(local) = &this.local_setup {
                            local.set_inputs_disabled(local.is_busy(), cx);
                        }
                        // Preselect only Translate for translation-only local models without
                        // overwriting any existing valid role selections.
                        this.ensure_default_role_models(cx);
                        this.show_status(
                            ui_fmt!(
                                "settings.providers.start_local_download.add_done",
                                label = label
                            ),
                            cx,
                        );
                        cx.emit(super::OnboardingEvent::Changed(SettingsChange::Providers));
                        cx.emit(super::OnboardingEvent::Changed(SettingsChange::Models));
                    }
                    Ok(None) => {
                        if let Some(local) = &mut this.local_setup {
                            local.downloading = None;
                        }
                        if let Some(local) = &this.local_setup {
                            local.set_inputs_disabled(local.is_busy(), cx);
                        }
                        this.show_status(
                            ui_text!("settings.providers.start_local_download.done"),
                            cx,
                        );
                    }
                    Err(err) => {
                        if let Some(local) = &mut this.local_setup {
                            local.downloading = None;
                        }
                        if let Some(local) = &this.local_setup {
                            local.set_inputs_disabled(local.is_busy(), cx);
                        }
                        this.show_error(err, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel_onboarding_local_download(&mut self, cx: &mut Context<Self>) {
        if let Some(local) = &self.local_setup
            && let Some(active) = &local.downloading
        {
            let _ = managed_local::local_model_cancel(active.id);
        }
        cx.notify();
    }

    pub(super) fn test_onboarding_provider(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.editor else {
            return;
        };
        if ed.is_busy() {
            return;
        }
        let kind = ed.kind;
        let base_url = ed.url_input.read(cx).value().trim().to_owned();
        let typed_key = ed.key_input.field().read(cx).value().trim().to_owned();
        let auth_mode = ed.auth_mode;
        let auth_header_name = {
            let s = ed.auth_header_name.read(cx).value().trim().to_owned();
            (!s.is_empty()).then_some(s)
        };
        let auth_header_prefix = {
            let s = ed.auth_header_prefix.read(cx).value().trim().to_owned();
            (!s.is_empty()).then_some(s)
        };
        let custom_headers = collect_pairs(&ed.custom_headers, cx);
        let query_params = collect_pairs(&ed.query_params, cx);

        if base_url.is_empty() {
            self.show_error(ui_text!("onboarding.providers.url_required"), cx);
            return;
        }

        let provider_id = ed
            .saved_provider_id
            .clone()
            .unwrap_or_else(|| format!("draft-{}", Uuid::new_v4()));

        ed.testing = true;
        if let Some(ed) = &self.editor {
            ed.set_inputs_disabled(true, cx);
        }
        cx.notify();

        let input = FetchModelsInput {
            provider_id,
            kind,
            base_url,
            api_key_override: (!typed_key.is_empty()).then_some(typed_key),
            auth_mode,
            auth_header_name,
            auth_header_prefix,
            custom_headers,
            query_params,
        };
        let task = self
            .runtime
            .spawn(async move { byok_test_connection(input).await });
        cx.spawn(async move |weak, cx| {
            let res = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                if let Some(ed) = &mut this.editor {
                    ed.testing = false;
                }
                if let Some(ed) = &this.editor {
                    ed.set_inputs_disabled(ed.is_busy(), cx);
                }
                match res {
                    Ok(result) if result.ok => this.show_status(result.message, cx),
                    Ok(result) => this.show_error(format_byok_error(&result.message), cx),
                    Err(err) => this.show_error(format_byok_error(&err), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn save_provider_and_advance(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ed) = &mut self.editor else {
            return;
        };
        if ed.is_busy() {
            return;
        }
        let clean_name = {
            let s = ed.name_input.read(cx).value().trim().to_owned();
            if s.is_empty() {
                ed.preset_name.clone()
            } else {
                s
            }
        };
        let clean_url = ed.url_input.read(cx).value().trim().to_owned();
        if clean_url.is_empty() {
            ed.url_input.focus_handle(cx).focus(window, cx);
            self.show_error(ui_text!("onboarding.providers.url_required"), cx);
            return;
        }
        if ed.auth_mode == AuthMode::OAuth && !ed.oauth_status.connected {
            self.show_error(ui_text!("onboarding.providers.sign_in_required"), cx);
            return;
        }
        let typed_key = ed.key_input.field().read(cx).value().trim().to_owned();
        if requires_api_key(ed.kind, ed.auth_mode) && typed_key.is_empty() && !ed.key_saved {
            ed.key_input.field().focus_handle(cx).focus(window, cx);
            self.show_error(
                ui_text!("settings.providers.save_provider_editor.api_key_input_required"),
                cx,
            );
            return;
        }

        let auth_mode = ed.auth_mode;
        let kind = ed.kind;
        let preset_id = ed.preset_id.clone();
        let auth_header_name = {
            let s = ed.auth_header_name.read(cx).value().trim().to_owned();
            (!s.is_empty()).then_some(s)
        };
        let auth_header_prefix = {
            let s = ed.auth_header_prefix.read(cx).value().trim().to_owned();
            (!s.is_empty()).then_some(s)
        };
        let custom_headers = collect_pairs(&ed.custom_headers, cx);
        let query_params = collect_pairs(&ed.query_params, cx);
        let existing_id = ed.saved_provider_id.clone();
        let existing = existing_id.is_some();
        let already_key_saved = ed.key_saved;

        let store = ProviderStore::new(&self.paths);
        let provider_id = match ProviderPreset::resolve_id(&store, &preset_id, existing_id) {
            Ok(id) => id,
            Err(message) => {
                self.show_error(message, cx);
                return;
            }
        };

        let previous = match existing.then(|| store.load(&provider_id)).transpose() {
            Ok(value) => value,
            Err(err) => {
                self.show_error(ui_fmt!("onboarding.providers.save_failed", err = err), cx);
                return;
            }
        };
        let mut file = previous.clone().unwrap_or_else(|| {
            ProviderFile::new(
                provider_id.clone(),
                clean_name.clone(),
                String::new(),
                String::new(),
            )
        });
        file.name = clean_name.clone();
        file.kind = serde_json::to_value(kind)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "openai_compat".into());
        file.base_url = clean_url;
        file.enabled = true;
        file.extra
            .insert("presetId".into(), Value::String(preset_id));
        file.extra.insert(
            "authMode".into(),
            serde_json::to_value(auth_mode).unwrap_or_else(|_| json!("default")),
        );
        match auth_header_name {
            Some(v) => {
                file.extra.insert("authHeaderName".into(), Value::String(v));
            }
            None => {
                file.extra.remove("authHeaderName");
            }
        }
        match auth_header_prefix {
            Some(v) => {
                file.extra
                    .insert("authHeaderPrefix".into(), Value::String(v));
            }
            None => {
                file.extra.remove("authHeaderPrefix");
            }
        }
        file.extra
            .insert("customHeaders".into(), json!(custom_headers));
        file.extra.insert("queryParams".into(), json!(query_params));

        ed.saving = true;
        if let Some(ed) = &self.editor {
            ed.set_inputs_disabled(true, cx);
        }
        cx.notify();

        let settings = self.store.clone();
        let key_id = provider_id.clone();
        let display_name = clean_name;
        let task = self.runtime.spawn(async move {
            let key_saved = already_key_saved || !typed_key.is_empty();
            if let Err(err) = store.save_edit(&file, previous.as_ref(), false, || {
                settings.patch_with_cleanup(
                    |settings| register_provider_id(settings, &key_id),
                    || {
                        if !typed_key.is_empty() {
                            byok_store_api_key(&key_id, Some(&typed_key))
                                .map_err(std::io::Error::other)?;
                        }
                        Ok(())
                    },
                )
            }) {
                return OnboardingSaveOutcome::FailedAtSave(ui_fmt!(
                    "onboarding.providers.save_failed",
                    err = err
                ));
            }
            let before_fetch = file.clone();
            let Some(input) = fetch_models_input(&file) else {
                return OnboardingSaveOutcome::FailedAtModelFetch {
                    provider_id: key_id,
                    key_saved,
                    err: ui_text!("settings.providers.refresh_provider.connection_auth_error")
                        .to_owned(),
                    usage_limit: false,
                };
            };

            match byok_fetch_models(input).await.and_then(require_models) {
                Ok(fetched) => {
                    file.models = fetched
                        .models
                        .into_iter()
                        .filter_map(|m| serde_json::to_value(m).ok())
                        .collect();
                    file.extra
                        .insert("lastConnectionStatus".into(), json!("verified"));
                    if let Err(err) = store.save_if_current(&file, &before_fetch) {
                        return OnboardingSaveOutcome::FailedAtModelFetch {
                            provider_id: key_id,
                            key_saved,
                            err: err.to_string(),
                            usage_limit: false,
                        };
                    }
                    OnboardingSaveOutcome::Success { display_name }
                }
                Err(err) => {
                    file.extra
                        .insert("lastConnectionStatus".into(), json!("failed"));
                    let err = match store.save_if_current(&file, &before_fetch) {
                        Ok(()) => err,
                        Err(error) => ui_fmt!("onboarding.providers.save_failed", err = error),
                    };
                    let usage_limit =
                        ByokErrorKind::classify(&err) == ByokErrorKind::ChatGptUsageLimitReached;
                    OnboardingSaveOutcome::FailedAtModelFetch {
                        provider_id: key_id,
                        key_saved,
                        err,
                        usage_limit,
                    }
                }
            }
        });

        cx.spawn_in(window, async move |weak, cx| {
            let outcome = task
                .await
                .unwrap_or_else(|e| OnboardingSaveOutcome::FailedAtSave(e.to_string()));
            let _ = weak.update_in(cx, |this, window, cx| {
                if let Some(ed) = &mut this.editor {
                    ed.saving = false;
                }
                if let Some(ed) = &this.editor {
                    ed.set_inputs_disabled(ed.is_busy(), cx);
                }
                match outcome {
                    OnboardingSaveOutcome::Success { display_name } => {
                        cx.emit(super::OnboardingEvent::Changed(SettingsChange::Providers));
                        this.editor = None;
                        this.show_status(
                            ui_fmt!("onboarding.providers.saved_status", name = display_name),
                            cx,
                        );
                        this.go_to_step(Step::Models, window, cx);
                    }
                    OnboardingSaveOutcome::FailedAtSave(err) => {
                        this.show_error(format_byok_error(&err), cx);
                    }
                    OnboardingSaveOutcome::FailedAtModelFetch {
                        provider_id,
                        key_saved,
                        err,
                        usage_limit,
                    } => {
                        // Preserve saved provider ID and saved API key so retrying only re-fetches
                        // models without creating a duplicate provider or forcing re-entry.
                        if let Some(ed) = &mut this.editor {
                            ed.saved_provider_id = Some(provider_id.clone());
                            ed.key_saved = key_saved;
                            ed.models_fetch_failed = true;
                            ed.usage_limit_reached = usage_limit;
                        }
                        cx.emit(super::OnboardingEvent::Changed(SettingsChange::Providers));
                        let clean_err = format_byok_error(&err);
                        this.show_error(
                            ui_fmt!("onboarding.providers.fetch_failed", err = clean_err),
                            cx,
                        );
                    }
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
    use mumo_core::paths::AppPaths;
    use std::fs;

    #[test]
    fn retry_reuses_existing_provider_id_without_duplicating_settings_entry() {
        let root =
            std::env::temp_dir().join(format!("mumo-ob-provider-id-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = AppPaths::new(root.join("config"), root.join("local"));
        let store = ProviderStore::new(&paths);

        let first = ProviderPreset::resolve_id(&store, "gemini", None).unwrap();
        assert_eq!(first, "gemini");

        // Save provider once, then simulate retrying after model fetch failure with saved_provider_id.
        let file = ProviderFile::new(
            first.clone(),
            "Gemini".into(),
            "gemini".into(),
            "https://generativelanguage.googleapis.com/v1beta".into(),
        );
        store.save(&file).expect("save provider");
        assert!(ProviderPreset::resolve_id(&store, "gemini", None).is_err());
        let retry = ProviderPreset::resolve_id(&store, "gemini", Some(first.clone())).unwrap();
        assert_eq!(retry, "gemini");

        // Registering the same provider ID twice must remain deduplicated in settings.extra.
        let mut settings = mumo_core::storage::SettingsFile::default();
        register_provider_id(&mut settings, &first);
        register_provider_id(&mut settings, &retry);
        let ids: Vec<String> = serde_json::from_value(
            settings
                .extra
                .get("providerIds")
                .cloned()
                .unwrap_or_default(),
        )
        .unwrap_or_default();
        assert_eq!(ids, vec!["gemini".to_string()]);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn oauth_provider_file_locks_official_endpoint_and_strips_custom_fields() {
        let file = OnboardingView::build_oauth_provider_file(
            ProviderFile::default(),
            "chatgpt-oauth",
            "ChatGPT",
        );
        assert_eq!(file.base_url, OPENAI_OFFICIAL_BASE_URL);
        assert_eq!(file.kind, "openai");
        assert_eq!(file.extra.get("authMode"), Some(&json!("oauth")));
        assert_eq!(file.extra.get("customHeaders"), Some(&json!([])));
        assert_eq!(file.extra.get("queryParams"), Some(&json!([])));
        assert!(!file.extra.contains_key("authHeaderName"));
        assert!(!file.extra.contains_key("authHeaderPrefix"));
    }
}
