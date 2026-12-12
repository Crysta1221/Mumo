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
    components::{
        ButtonSize, ButtonVariant, SelectOption, mumo_button, mumo_icon_button, mumo_select,
        reveal::reveal_lazy,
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
    pub(super) key_input: Entity<InputState>,
    pub(super) auth_mode: AuthMode,
    pub(super) auth_header_name: Entity<InputState>,
    pub(super) auth_header_prefix: Entity<InputState>,
    pub(super) custom_headers: Vec<PairInputRow>,
    pub(super) query_params: Vec<PairInputRow>,
    pub(super) advanced_open: bool,
    pub(super) key_guide_open: bool,
    pub(super) reveal_key: bool,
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
            &self.key_input,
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
        provider_id: String,
        display_name: String,
    },
    FailedAtSave(String),
    FailedAtKeySave {
        provider_id: String,
        err: String,
    },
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
        let key_input = cx.new(|cx| InputState::new(window, cx).masked(true));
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
            key_input.focus_handle(cx).focus(window, cx);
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
            reveal_key: false,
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

    fn build_oauth_provider_file(
        store: &ProviderStore,
        provider_id: &str,
        preset_id: &str,
        preset_name: &str,
    ) -> ProviderFile {
        let mut file = store.load(provider_id).unwrap_or_else(|_| {
            ProviderFile::new(
                provider_id.to_owned(),
                preset_name.to_owned(),
                String::new(),
                String::new(),
            )
        });
        file.name = preset_name.to_owned();
        file.kind = "openai".into();
        file.base_url = OPENAI_OFFICIAL_BASE_URL.to_owned();
        file.enabled = true;
        file.extra
            .insert("presetId".into(), Value::String(preset_id.to_owned()));
        file.extra.insert("authMode".into(), json!("oauth"));
        file.extra.insert("customHeaders".into(), json!([]));
        file.extra.insert("queryParams".into(), json!([]));
        file.extra.remove("authHeaderName");
        file.extra.remove("authHeaderPrefix");
        file
    }

    fn start_onboarding_oauth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.editor else {
            return;
        };
        if ed.is_busy() {
            return;
        }
        let store = ProviderStore::new(&self.paths);
        let provider_id =
            match ProviderPreset::resolve_id(&store, &ed.preset_id, ed.saved_provider_id.clone()) {
                Ok(id) => id,
                Err(message) => {
                    self.show_error(message, cx);
                    return;
                }
            };
        let preset_id = ed.preset_id.clone();
        let preset_name = ed.preset_name.clone();

        ed.oauth_signing_in = true;
        ed.models_fetch_failed = false;
        ed.usage_limit_reached = false;
        if let Some(ed) = &self.editor {
            ed.set_inputs_disabled(true, cx);
        }
        cx.notify();

        let paths = Arc::new(self.paths.clone());
        let id = provider_id.clone();
        let task = self.runtime.spawn(async move {
            let status = match start_chatgpt_oauth(&id).await {
                Ok(status) => status,
                Err(err) => return OnboardingOAuthOutcome::Failed(err),
            };
            let store = ProviderStore::new(&paths);
            let mut file = Self::build_oauth_provider_file(&store, &id, &preset_id, &preset_name);
            if let Err(err) = store.save(&file) {
                return OnboardingOAuthOutcome::Failed(ui_fmt!(
                    "onboarding.providers.save_failed",
                    err = err
                ));
            }
            let Some(input) = fetch_models_input(&file) else {
                return OnboardingOAuthOutcome::SignedInModelFetchFailed {
                    provider_id: id,
                    status,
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
                    if let Err(err) = store.save(&file) {
                        return OnboardingOAuthOutcome::SignedInModelFetchFailed {
                            provider_id: id,
                            status,
                            err: err.to_string(),
                            usage_limit: false,
                        };
                    }
                    OnboardingOAuthOutcome::Success {
                        provider_id: id,
                        status,
                    }
                }
                Err(err) => {
                    file.extra
                        .insert("lastConnectionStatus".into(), json!("failed"));
                    let _ = store.save(&file);
                    let usage_limit =
                        ByokErrorKind::classify(&err) == ByokErrorKind::ChatGptUsageLimitReached;
                    OnboardingOAuthOutcome::SignedInModelFetchFailed {
                        provider_id: id,
                        status,
                        err,
                        usage_limit,
                    }
                }
            }
        });

        cx.spawn_in(window, async move |weak, cx| {
            let outcome = task
                .await
                .unwrap_or_else(|e| OnboardingOAuthOutcome::Failed(e.to_string()));
            let _ = weak.update_in(cx, |this, window, cx| {
                if let Some(ed) = &mut this.editor {
                    ed.oauth_signing_in = false;
                }
                if let Some(ed) = &this.editor {
                    ed.set_inputs_disabled(ed.is_busy(), cx);
                }
                match outcome {
                    OnboardingOAuthOutcome::Success {
                        provider_id,
                        status,
                    } => {
                        let name = this.editor.as_ref().map_or_else(
                            || ui_text!("settings.providers.chatgpt_subscription").to_owned(),
                            |e| e.preset_name.clone(),
                        );
                        if let Some(ed) = &mut this.editor {
                            ed.saved_provider_id = Some(provider_id.clone());
                            ed.oauth_status = status;
                            ed.models_fetch_failed = false;
                            ed.usage_limit_reached = false;
                        }
                        let mut welcome = false;
                        this.patch_settings(
                            SettingsChange::Providers,
                            |settings| {
                                register_provider_id(settings, &provider_id);
                                welcome = mark_chatgpt_welcome(settings);
                            },
                            cx,
                        );
                        this.chatgpt_welcome = welcome;
                        this.editor = None;
                        this.show_status(
                            ui_fmt!("onboarding.providers.saved_status", name = name),
                            cx,
                        );
                        // Advance to the common Model Setup step for ChatGPT as well.
                        this.go_to_step(Step::Models, window, cx);
                    }
                    OnboardingOAuthOutcome::SignedInModelFetchFailed {
                        provider_id,
                        status,
                        err,
                        usage_limit,
                    } => {
                        // Preserve the completed OAuth login and saved provider ID so the user can
                        // retry fetching models without logging in again or creating a duplicate.
                        if let Some(ed) = &mut this.editor {
                            ed.saved_provider_id = Some(provider_id.clone());
                            ed.oauth_status = status;
                            ed.models_fetch_failed = true;
                            ed.usage_limit_reached = usage_limit;
                        }
                        let mut welcome = false;
                        this.patch_settings(
                            SettingsChange::Providers,
                            |settings| {
                                register_provider_id(settings, &provider_id);
                                welcome = mark_chatgpt_welcome(settings);
                            },
                            cx,
                        );
                        this.chatgpt_welcome = welcome;
                        let clean_err = format_byok_error(&err);
                        this.show_error(
                            ui_fmt!("onboarding.providers.fetch_failed", err = clean_err),
                            cx,
                        );
                    }
                    OnboardingOAuthOutcome::Failed(err) => {
                        let clean_err = format_byok_error(&err);
                        this.show_error(clean_err, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn retry_onboarding_oauth_model_fetch(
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
        let Some(provider_id) = ed.saved_provider_id.clone() else {
            return;
        };
        let display_name = ed.preset_name.clone();
        ed.saving = true;
        if let Some(ed) = &self.editor {
            ed.set_inputs_disabled(true, cx);
        }
        cx.notify();

        let paths = Arc::new(self.paths.clone());
        let id = provider_id.clone();
        let task = self.runtime.spawn(async move {
            let store = ProviderStore::new(&paths);
            let mut file = store.load(&id).map_err(|e| e.to_string())?;
            let input = fetch_models_input(&file).ok_or_else(|| {
                ui_text!("settings.providers.refresh_provider.connection_auth_error").to_owned()
            })?;
            let fetched = byok_fetch_models(input).await.and_then(require_models)?;
            file.models = fetched
                .models
                .into_iter()
                .filter_map(|m| serde_json::to_value(m).ok())
                .collect();
            file.extra
                .insert("lastConnectionStatus".into(), json!("verified"));
            store.save(&file).map_err(|e| e.to_string())?;
            Ok::<(), String>(())
        });

        cx.spawn_in(window, async move |weak, cx| {
            let res = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update_in(cx, |this, window, cx| {
                if let Some(ed) = &mut this.editor {
                    ed.saving = false;
                }
                if let Some(ed) = &this.editor {
                    ed.set_inputs_disabled(ed.is_busy(), cx);
                }
                match res {
                    Ok(()) => {
                        this.editor = None;
                        this.show_status(
                            ui_fmt!("onboarding.providers.saved_status", name = display_name),
                            cx,
                        );
                        cx.emit(super::OnboardingEvent::Changed(SettingsChange::Providers));
                        this.go_to_step(Step::Models, window, cx);
                    }
                    Err(err) => {
                        let kind = ByokErrorKind::classify(&err);
                        if let Some(ed) = &mut this.editor {
                            ed.models_fetch_failed = true;
                            ed.usage_limit_reached =
                                kind == ByokErrorKind::ChatGptUsageLimitReached;
                            if kind == ByokErrorKind::OAuthReauthRequired {
                                ed.oauth_status.connected = false;
                            }
                        }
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

    fn sign_out_onboarding_oauth(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.editor else {
            return;
        };
        if ed.is_busy() {
            return;
        }
        let Some(provider_id) = ed.saved_provider_id.clone() else {
            return;
        };
        ed.oauth_signing_in = true;
        if let Some(ed) = &self.editor {
            ed.set_inputs_disabled(true, cx);
        }
        cx.notify();

        let id = provider_id.clone();
        let task = self
            .runtime
            .spawn(async move { sign_out_chatgpt_oauth(&id).await });
        cx.spawn(async move |weak, cx| {
            let res = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                if let Some(ed) = &mut this.editor {
                    ed.oauth_signing_in = false;
                    if res.is_ok() && ed.saved_provider_id.as_deref() == Some(provider_id.as_str())
                    {
                        ed.oauth_status = OAuthStatus::default();
                        ed.models_fetch_failed = false;
                        ed.usage_limit_reached = false;
                    }
                }
                if let Some(ed) = &this.editor {
                    ed.set_inputs_disabled(ed.is_busy(), cx);
                }
                match res {
                    Ok(()) => {
                        this.show_status(ui_text!("settings.providers.oauth.signed_out_done"), cx);
                    }
                    Err(err) => this.show_error(format_byok_error(&err), cx),
                }
                cx.notify();
            });
        })
        .detach();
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
        let typed_key = ed.key_input.read(cx).value().trim().to_owned();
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
        let typed_key = ed.key_input.read(cx).value().trim().to_owned();
        if requires_api_key(ed.kind, ed.auth_mode) && typed_key.is_empty() && !ed.key_saved {
            ed.key_input.focus_handle(cx).focus(window, cx);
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
        let already_key_saved = ed.key_saved;

        let store = ProviderStore::new(&self.paths);
        let provider_id = match ProviderPreset::resolve_id(&store, &preset_id, existing_id) {
            Ok(id) => id,
            Err(message) => {
                self.show_error(message, cx);
                return;
            }
        };

        let mut file = store.load(&provider_id).unwrap_or_else(|_| {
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

        let paths = Arc::new(self.paths.clone());
        let key_id = provider_id.clone();
        let display_name = clean_name;
        let task = self.runtime.spawn(async move {
            let store = ProviderStore::new(&paths);
            if let Err(err) = store.save(&file) {
                return OnboardingSaveOutcome::FailedAtSave(ui_fmt!(
                    "onboarding.providers.save_failed",
                    err = err
                ));
            }

            let mut key_saved = already_key_saved;
            if !typed_key.is_empty() {
                if let Err(err) = byok_store_api_key(&key_id, Some(&typed_key)) {
                    return OnboardingSaveOutcome::FailedAtKeySave {
                        provider_id: key_id,
                        err,
                    };
                }
                key_saved = true;
            }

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
                    if let Err(err) = store.save(&file) {
                        return OnboardingSaveOutcome::FailedAtModelFetch {
                            provider_id: key_id,
                            key_saved,
                            err: err.to_string(),
                            usage_limit: false,
                        };
                    }
                    OnboardingSaveOutcome::Success {
                        provider_id: key_id,
                        display_name,
                    }
                }
                Err(err) => {
                    file.extra
                        .insert("lastConnectionStatus".into(), json!("failed"));
                    let _ = store.save(&file);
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
                    OnboardingSaveOutcome::Success {
                        provider_id,
                        display_name,
                    } => {
                        let pid = provider_id.clone();
                        this.patch_settings(
                            SettingsChange::Providers,
                            move |settings| register_provider_id(settings, &pid),
                            cx,
                        );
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
                    OnboardingSaveOutcome::FailedAtKeySave { provider_id, err } => {
                        if let Some(ed) = &mut this.editor {
                            ed.saved_provider_id = Some(provider_id);
                        }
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
                        let pid = provider_id.clone();
                        this.patch_settings(
                            SettingsChange::Providers,
                            move |settings| register_provider_id(settings, &pid),
                            cx,
                        );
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

    fn render_kv_block(
        label: &'static str,
        add_label: &'static str,
        is_query: bool,
        busy: bool,
        rows: &[PairInputRow],
        p: &mumo_core::theme::ThemePalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut col = div().flex().flex_col().gap(px(6.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(field_label(label, p))
                .child(
                    mumo_button(
                        SharedString::from(format!("ob-kv-add-{label}")),
                        ButtonVariant::Ghost,
                        ButtonSize::Default,
                        p,
                    )
                    .disabled(busy)
                    .child(icon(I::Plus, 15.))
                    .child(add_label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(ed) = &mut this.editor {
                            let row = PairInputRow {
                                name: cx.new(|cx| {
                                    InputState::new(window, cx).placeholder(if is_query {
                                        ui_text!("settings.providers.kv_editor_block.key")
                                    } else {
                                        ui_text!("settings.providers.open_provider_editor.header")
                                    })
                                }),
                                value: cx.new(|cx| {
                                    InputState::new(window, cx).placeholder(ui_text!(
                                        "settings.providers.open_provider_editor.placeholder_2"
                                    ))
                                }),
                            };
                            if is_query {
                                ed.query_params.push(row);
                            } else {
                                ed.custom_headers.push(row);
                            }
                            cx.notify();
                        }
                    })),
                ),
        );

        for (index, row) in rows.iter().enumerate() {
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_1().min_w_0().child(
                        input_shell(p, Input::new(&row.name)).when(busy, |d| d.opacity(0.55)),
                    ))
                    .child(div().flex_1().min_w_0().child(
                        input_shell(p, Input::new(&row.value)).when(busy, |d| d.opacity(0.55)),
                    ))
                    .child(
                        mumo_button(
                            SharedString::from(format!("ob-kv-del-{label}-{index}")),
                            ButtonVariant::Destructive,
                            ButtonSize::Icon,
                            p,
                        )
                        .accessibility_label(ui_text!("common.delete"))
                        .child(icon(I::Trash, 16.))
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(ed) = &mut this.editor {
                                if is_query {
                                    if index < ed.query_params.len() {
                                        ed.query_params.remove(index);
                                    }
                                } else if index < ed.custom_headers.len() {
                                    ed.custom_headers.remove(index);
                                }
                                cx.notify();
                            }
                        })),
                    ),
            );
        }
        col
    }

    fn render_extra_fields(
        ed: &OnboardingProviderEditor,
        busy: bool,
        include_identity: bool,
        include_key: bool,
        p: mumo_core::theme::ThemePalette,
        scheme: mumo_core::theme::ColorScheme,
        cx: &mut Context<Self>,
    ) -> (Div, Div) {
        let mut auth_fields = div().flex().flex_col().gap(px(14.));

        if include_identity {
            auth_fields = auth_fields
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(field_label(
                            ui_text!("settings.providers.open_provider_editor.connection"),
                            &p,
                        ))
                        .child(
                            input_shell(&p, Input::new(&ed.name_input))
                                .when(busy, |d| d.opacity(0.55)),
                        ),
                )
                .when(!ed.is_local_server(), |col| {
                    col.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label(
                                ui_text!("settings.providers.provider_editor_subpage.url"),
                                &p,
                            ))
                            .child(
                                input_shell(&p, Input::new(&ed.url_input))
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                    )
                });
        }

        if include_key {
            auth_fields = auth_fields.child(Self::render_key_input_field(ed, busy, &p, cx));
        }

        auth_fields = auth_fields.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field_label(
                    ui_text!("settings.providers.open_provider_editor.auth"),
                    &p,
                ))
                .child(
                    mumo_select(
                        "ob-provider-auth-mode",
                        AUTH_OPTIONS
                            .iter()
                            .map(|(_, key, label)| SelectOption::new(*key, label()))
                            .collect(),
                        auth_mode_key(ed.auth_mode),
                        &p,
                        scheme,
                    )
                    .w_full(true)
                    .disabled(busy)
                    .on_change(cx.listener(|this, key, _, cx| {
                        if let Some((mode, _, _)) =
                            AUTH_OPTIONS.iter().find(|(_, value, _)| value == key)
                            && let Some(ed) = &mut this.editor
                        {
                            ed.auth_mode = *mode;
                            cx.notify();
                        }
                    })),
                ),
        );

        if ed.auth_mode == AuthMode::CustomHeader {
            auth_fields = auth_fields.child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label(
                                ui_text!("settings.providers.open_provider_editor.header"),
                                &p,
                            ))
                            .child(
                                input_shell(&p, Input::new(&ed.auth_header_name))
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label(
                                ui_text!(
                                    "settings.providers.provider_editor_subpage.field_label_2"
                                ),
                                &p,
                            ))
                            .child(
                                input_shell(&p, Input::new(&ed.auth_header_prefix))
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                    ),
            );
        }

        let connection_fields = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(Self::render_kv_block(
                ui_text!("settings.providers.provider_editor_subpage.custom_header"),
                ui_text!("settings.providers.provider_editor_subpage.header_add"),
                false,
                busy,
                &ed.custom_headers,
                &p,
                cx,
            ))
            .child(Self::render_kv_block(
                ui_text!("settings.providers.provider_editor_subpage.query"),
                ui_text!("settings.providers.provider_editor_subpage.add"),
                true,
                busy,
                &ed.query_params,
                &p,
                cx,
            ));

        (auth_fields, connection_fields)
    }

    fn render_key_input_field(
        ed: &OnboardingProviderEditor,
        busy: bool,
        p: &mumo_core::theme::ThemePalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let label = if requires_api_key(ed.kind, ed.auth_mode) {
            ui_text!("settings.providers.provider_editor_subpage.api_key")
        } else {
            ui_text!("settings.providers.provider_editor_subpage.api_key_optional")
        };
        let guide = api_key_guide(ed.kind, &ed.preset_id);
        let weak_err = cx.entity().downgrade();

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when_some(guide, |col, guide| {
                col.child(render_api_key_guide(
                    "ob-provider",
                    guide,
                    ed.key_guide_open,
                    busy,
                    p,
                    cx.listener(|this, _, _, cx| {
                        if let Some(ed) = &mut this.editor {
                            ed.key_guide_open = !ed.key_guide_open;
                            cx.notify();
                        }
                    }),
                    move |msg, _, cx| {
                        let _ = weak_err.update(cx, |this, cx| this.show_error(msg, cx));
                    },
                ))
            })
            .child(field_label(label, p))
            .child(
                input_shell(
                    p,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_1().min_w_0().child(Input::new(&ed.key_input)))
                        .child(
                            mumo_icon_button(
                                "ob-provider-key-reveal",
                                if ed.reveal_key { I::EyeSlash } else { I::Eye },
                                if ed.reveal_key {
                                    ui_text!("settings.providers.provider_editor_subpage.hide_key")
                                } else {
                                    ui_text!("settings.providers.provider_editor_subpage.show_key")
                                },
                                ButtonSize::IconXs,
                                p,
                            )
                            .disabled(busy)
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    if let Some(ed) = &mut this.editor {
                                        ed.reveal_key = !ed.reveal_key;
                                        ed.key_input.update(cx, |input, cx| {
                                            input.set_masked(!ed.reveal_key, window, cx);
                                        });
                                        cx.notify();
                                    }
                                },
                            )),
                        ),
                )
                .when(busy, |d| d.opacity(0.55)),
            )
    }

    fn render_local_setup(
        &self,
        local: &OnboardingLocalSetup,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let busy = local.is_busy();
        let hover = hover_bg(&p);
        let repo_input = local.repo_input.clone();

        let mut rec_card = group_surface(&p);
        for (index, item) in RECOMMENDED_LOCAL_MODELS.iter().enumerate() {
            let is_installed = local
                .installed
                .iter()
                .any(|m| m.repo.eq_ignore_ascii_case(item.repo));
            let is_selected = local
                .repository
                .as_ref()
                .is_some_and(|r| r.repo.eq_ignore_ascii_case(item.repo));
            let repo_id = item.repo;
            let input_for_click = repo_input.clone();
            let tag = if item.translation_only {
                ui_text!("settings.providers.local_models_subpage.recommended_tag_translate")
            } else {
                ui_text!("settings.providers.local_models_subpage.recommended_tag_chat")
            };
            rec_card = rec_card.child(
                div()
                    .id(("ob-local-rec", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(11.))
                    .when(index > 0, |row| {
                        row.border_t_1().border_color(surface_border(&p))
                    })
                    .when(is_selected, |row| row.bg(rgba_alpha(p.primary, 0.10)))
                    .when(!busy, |row| {
                        row.cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                input_for_click.update(cx, |input, cx| {
                                    input.set_value(repo_id, window, cx);
                                });
                                this.inspect_onboarding_local_repo(cx);
                            }))
                    })
                    .when(busy, |row| row.opacity(0.6))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(item.title),
                                    )
                                    .child(
                                        div()
                                            .px(px(7.))
                                            .py(px(1.))
                                            .rounded_full()
                                            .bg(rgba_alpha(p.primary, 0.12))
                                            .text_color(rgb(p.primary.rgb()))
                                            .text_size(px(10.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(tag),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(17.))
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child((item.description)()),
                            ),
                    )
                    .child(if is_installed {
                        div()
                            .px(px(9.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(rgba_alpha(
                                p.status.good.color,
                                p.status.good.background_alpha,
                            ))
                            .text_color(rgb(p.status.good.color.rgb()))
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(ui_text!(
                                "settings.providers.local_models_subpage.installed_badge"
                            ))
                            .into_any_element()
                    } else {
                        div()
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(icon(I::ArrowRight, 15.))
                            .into_any_element()
                    }),
            );
        }

        let mut add_body = div().flex().flex_col().gap(px(12.)).p(px(16.));
        let repo_form = div().child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field_label(
                    ui_text!("settings.providers.local_models_subpage.field_label"),
                    &p,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div().flex_1().min_w_0().child(
                                input_shell(&p, Input::new(&local.repo_input))
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                        )
                        .child(
                            mumo_button(
                                "ob-local-inspect",
                                ButtonVariant::Outline,
                                ButtonSize::Default,
                                &p,
                            )
                            .disabled(busy)
                            .child(if local.inspecting {
                                ui_text!("settings.providers.local_models_subpage.label")
                            } else {
                                ui_text!("settings.providers.local_models_subpage.model")
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.inspect_onboarding_local_repo(cx);
                            })),
                        ),
                ),
        );

        if local.inspecting {
            add_body = add_body.child(ui_text!("settings.providers.local_models_subpage.label"));
        } else if let Some(repo) = &local.repository {
            let weak_select = cx.entity().downgrade();
            let weak_err = cx.entity().downgrade();
            add_body = add_body.child(render_repository_picker(
                "ob-local",
                &self.paths,
                repo,
                local.selected_variant.as_deref(),
                local.variant_picker_open,
                busy,
                &p,
                LocalPickerCallbacks {
                    on_toggle_picker: Box::new(cx.listener(|this, _, _, cx| {
                        if let Some(local) = &mut this.local_setup {
                            local.variant_picker_open = !local.variant_picker_open;
                            cx.notify();
                        }
                    })),
                    on_select_variant: Box::new(move |file, _, _, cx| {
                        let _ = weak_select.update(cx, |this, cx| {
                            if let Some(local) = &mut this.local_setup {
                                local.selected_variant = Some(file);
                                local.variant_picker_open = false;
                                cx.notify();
                            }
                        });
                    }),
                    on_start_download: Box::new(cx.listener(|this, _, _, cx| {
                        this.start_onboarding_local_download(cx);
                    })),
                    on_open_terms_error: Box::new(move |msg, _, cx| {
                        let _ = weak_err.update(cx, |this, cx| this.show_error(msg, cx));
                    }),
                },
            ));
        }

        if let Some(active) = &local.downloading {
            add_body = add_body.child(render_download_progress(
                "ob-local",
                active,
                &p,
                cx.listener(|this, _, _, cx| {
                    this.cancel_onboarding_local_download(cx);
                }),
            ));
        }

        let mut root = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .child(rec_card)
            .when(busy || local.repository.is_some(), |root| {
                root.child(group_surface(&p).child(add_body))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div().flex().child(
                            mumo_button("ob-custom-repo", ButtonVariant::Ghost, ButtonSize::Sm, &p)
                                .disabled(busy)
                                .child(icon(
                                    if local.custom_repo_open {
                                        I::CaretDown
                                    } else {
                                        I::CaretRight
                                    },
                                    13.,
                                ))
                                .child(ui_text!("onboarding.providers.custom_repo"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(local) = &mut this.local_setup {
                                        local.custom_repo_open = !local.custom_repo_open;
                                        cx.notify();
                                    }
                                })),
                        ),
                    )
                    .when(local.custom_repo_open, |d| d.child(repo_form)),
            );

        if !local.installed.is_empty() {
            let mut installed_card = group_surface(&p);
            for (index, model) in local.installed.iter().enumerate() {
                installed_card = installed_card.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.))
                        .px(px(14.))
                        .py(px(10.))
                        .when(index > 0, |row| {
                            row.border_t_1().border_color(surface_border(&p))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(SharedString::from(local_model_label(&model.file))),
                        )
                        .child(
                            div()
                                .px(px(9.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(rgba_alpha(
                                    p.status.good.color,
                                    p.status.good.background_alpha,
                                ))
                                .text_color(rgb(p.status.good.color.rgb()))
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(ui_text!(
                                    "settings.providers.local_models_subpage.installed_badge"
                                )),
                        ),
                );
            }
            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(field_label(
                        ui_text!("settings.providers.local_models_subpage.add_model"),
                        &p,
                    ))
                    .child(installed_card),
            );
        }

        // Keep Ollama and LM Studio easily accessible from the local setup screen as well.
        let saved = super::list_providers(&self.paths);
        let ollama_preset = OTHER_PRESETS
            .iter()
            .copied()
            .find(|p| p.preset_id == "ollama" && !p.existing(&saved).is_some_and(preset_is_ready));
        let lmstudio_preset = OTHER_PRESETS.iter().copied().find(|p| {
            p.preset_id == "lmstudio" && !p.existing(&saved).is_some_and(preset_is_ready)
        });
        if ollama_preset.is_some() || lmstudio_preset.is_some() {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(8.))
                    .px(px(2.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(ui_text!("onboarding.providers.local_other_servers")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .when_some(ollama_preset, |row, preset| {
                                row.child(
                                    mumo_button(
                                        "ob-local-switch-ollama",
                                        ButtonVariant::Outline,
                                        ButtonSize::Sm,
                                        &p,
                                    )
                                    .disabled(busy)
                                    .child((preset.name)())
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.local_setup = None;
                                            this.open_preset_editor(preset, window, cx);
                                        },
                                    )),
                                )
                            })
                            .when_some(lmstudio_preset, |row, preset| {
                                row.child(
                                    mumo_button(
                                        "ob-local-switch-lmstudio",
                                        ButtonVariant::Outline,
                                        ButtonSize::Sm,
                                        &p,
                                    )
                                    .disabled(busy)
                                    .child((preset.name)())
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.local_setup = None;
                                            this.open_preset_editor(preset, window, cx);
                                        },
                                    )),
                                )
                            }),
                    ),
            );
        }

        root.into_any_element()
    }

    pub(super) fn render_providers(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let scheme = self.scheme;

        if let Some(local) = &self.local_setup {
            return self.render_local_setup(local, cx);
        }

        if let Some(ed) = &self.editor {
            let busy = ed.is_busy();

            if ed.is_chatgpt_oauth() {
                let connected = ed.oauth_status.connected;
                let weak_err = cx.entity().downgrade();
                let mut col = div().flex().flex_col().gap(px(14.)).w_full();

                if !connected {
                    col = col.child(div().pt(px(4.)).child(render_chatgpt_sign_in_button(
                        "ob-provider-oauth-signin",
                        false,
                        ed.oauth_signing_in,
                        busy,
                        &p,
                        cx.listener(|this, _, window, cx| {
                            this.start_onboarding_oauth(window, cx);
                        }),
                    )));
                    return col.into_any_element();
                }

                let status_text = if let Some(email) =
                    ed.oauth_status.email.as_deref().filter(|e| !e.is_empty())
                {
                    ui_fmt!("settings.providers.oauth.connected_as", email = email)
                } else {
                    ui_text!("settings.providers.oauth.connected").to_owned()
                };

                col = col
                    .child(
                        group_surface(&p).child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(12.))
                                .p(px(16.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .text_size(px(13.))
                                        .text_color(rgb(p.status.good.color.rgb()))
                                        .line_height(px(20.))
                                        .child(icon(I::CheckCircle, 16.).flex_shrink_0().mt(px(2.)))
                                        .child(
                                            div().min_w_0().child(SharedString::from(status_text)),
                                        ),
                                )
                                .when(ed.models_fetch_failed, |card| {
                                    card.child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(17.))
                                            .text_color(rgb(p.muted_foreground.rgb()))
                                            .child(ui_text!(
                                                "onboarding.providers.oauth_retry_hint"
                                            )),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .flex_wrap()
                                        .gap(px(8.))
                                        .child(render_chatgpt_sign_in_button(
                                            "ob-provider-oauth-resignin",
                                            true,
                                            ed.oauth_signing_in,
                                            busy,
                                            &p,
                                            cx.listener(|this, _, window, cx| {
                                                this.start_onboarding_oauth(window, cx);
                                            }),
                                        ))
                                        .child(
                                            mumo_button(
                                                "ob-provider-oauth-signout",
                                                ButtonVariant::Ghost,
                                                ButtonSize::Default,
                                                &p,
                                            )
                                            .disabled(busy)
                                            .child(ui_text!("settings.providers.oauth.sign_out"))
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.sign_out_onboarding_oauth(cx);
                                                }),
                                            ),
                                        ),
                                ),
                        ),
                    )
                    .child(render_chatgpt_usage_banner(
                        "ob-oauth",
                        ed.usage_limit_reached,
                        &p,
                        move |msg, _, cx| {
                            let _ = weak_err.update(cx, |this, cx| this.show_error(msg, cx));
                        },
                    ));

                return col.into_any_element();
            }

            // Custom Gateway: show full custom connection fields upfront.
            if ed.is_gateway {
                let identity_col = div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(ui_text!("onboarding.providers.gateway_hint")),
                    )
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(field_label(
                                        ui_text!(
                                            "settings.providers.open_provider_editor.connection"
                                        ),
                                        &p,
                                    ))
                                    .child(
                                        input_shell(&p, Input::new(&ed.name_input))
                                            .when(busy, |d| d.opacity(0.55)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(field_label(
                                        ui_text!(
                                            "settings.providers.provider_editor_subpage.field_label"
                                        ),
                                        &p,
                                    ))
                                    .child(
                                        mumo_select(
                                            "ob-provider-gw-kind",
                                            GATEWAY_KINDS
                                                .iter()
                                                .map(|(k, label)| {
                                                    SelectOption::new(kind_key(*k), label())
                                                })
                                                .collect(),
                                            kind_key(ed.kind),
                                            &p,
                                            scheme,
                                        )
                                        .w_full(true)
                                        .disabled(busy)
                                        .on_change(
                                            cx.listener(|this, key, _, cx| {
                                                if let Some((kind, _)) = GATEWAY_KINDS
                                                    .iter()
                                                    .find(|(k, _)| kind_key(*k) == *key)
                                                    && let Some(ed) = &mut this.editor
                                                {
                                                    ed.kind = *kind;
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label(
                                ui_text!("settings.providers.provider_editor_subpage.gateway_url"),
                                &p,
                            ))
                            .child(
                                input_shell(&p, Input::new(&ed.url_input))
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                    );

                let (auth_fields, connection_fields) =
                    Self::render_extra_fields(ed, busy, false, false, p, scheme, cx);
                let key_field = (ed.auth_mode != AuthMode::None)
                    .then(|| Self::render_key_input_field(ed, busy, &p, cx));
                return div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .w_full()
                    .child(identity_col)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .pt(px(16.))
                            .border_t_1()
                            .border_color(surface_border(&p))
                            .child(auth_fields)
                            .children(key_field)
                            .child(connection_fields),
                    )
                    .into_any_element();
            }

            // Standard API-key or local-server presets: guide ONLY the required input upfront,
            // keeping connection name / Base URL / auth / headers collapsed under Advanced.
            let is_local_server = ed.is_local_server();
            let adv_open = ed.advanced_open;
            let weak = cx.entity().downgrade();
            let advanced = reveal_lazy("ob-provider-adv-reveal", adv_open, move |_, cx| {
                weak.update(cx, |this, cx| {
                    let Some(ed) = &this.editor else {
                        return div().into_any_element();
                    };
                    let (auth_fields, connection_fields) = Self::render_extra_fields(
                        ed,
                        ed.is_busy(),
                        true,
                        ed.is_local_server(),
                        p,
                        scheme,
                        cx,
                    );
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .pt(px(8.))
                        .child(auth_fields)
                        .child(connection_fields)
                        .into_any_element()
                })
                .unwrap_or_else(|_| div().into_any_element())
            });

            let mut form = div().flex().flex_col().gap(px(14.)).w_full().child(
                div()
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(if is_local_server {
                        ui_text!("onboarding.providers.local_server_hint")
                    } else {
                        ui_text!("onboarding.providers.api_key_hint")
                    }),
            );

            if is_local_server {
                form = form.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(field_label(
                            ui_text!("settings.providers.provider_editor_subpage.url"),
                            &p,
                        ))
                        .child(
                            input_shell(&p, Input::new(&ed.url_input))
                                .when(busy, |d| d.opacity(0.55)),
                        ),
                );
            } else if ed.auth_mode != AuthMode::None {
                form = form.child(Self::render_key_input_field(ed, busy, &p, cx));
            }

            if ed.models_fetch_failed && ed.key_saved {
                form = form.child(
                    div()
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(rgba_alpha(p.status.warn.color, 0.4))
                        .bg(rgba_alpha(
                            p.status.warn.color,
                            p.status.warn.background_alpha,
                        ))
                        .text_size(px(12.))
                        .line_height(px(17.))
                        .text_color(rgb(p.foreground.rgb()))
                        .child(ui_text!("onboarding.providers.key_saved_retry_hint")),
                );
            }

            form = form.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .items_start()
                    .pt(px(6.))
                    .border_t_1()
                    .border_color(surface_border(&p))
                    .child(
                        mumo_button(
                            "ob-provider-adv-toggle",
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            &p,
                        )
                        .disabled(busy)
                        .child(icon(
                            if adv_open {
                                I::CaretDown
                            } else {
                                I::CaretRight
                            },
                            13.,
                        ))
                        .child(ui_text!(
                            "settings.providers.provider_editor_subpage.auth_header_settings"
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(ed) = &mut this.editor {
                                ed.advanced_open = !ed.advanced_open;
                                cx.notify();
                            }
                        })),
                    )
                    .child(div().w_full().child(advanced)),
            );

            return form.into_any_element();
        }

        // Provider Choice Screen: 3 equal-sized primary cards (Gemini, ChatGPT, Translate on this PC)
        // + compact collapsible "Other connection options" disclosure.
        let saved = super::list_providers(&self.paths);
        let local_count =
            managed_local::local_models_list(&self.paths).map_or(0, |list| list.len());
        let hover = hover_bg(&p);
        let narrow = window.viewport_size().width < px(560.);

        let is_preset_connected = |preset: ProviderPreset| -> bool {
            if preset.kind == ProviderKind::ManagedLocal {
                local_count > 0
            } else {
                preset.existing(&saved).is_some_and(preset_is_ready)
            }
        };

        let primary_grid = div()
            .grid()
            .grid_cols(if narrow { 1 } else { 3 })
            .gap(px(12.))
            .w_full()
            .children(PRIMARY_PRESETS.into_iter().map(|preset| {
                let is_conn = is_preset_connected(preset);
                div()
                    .id(SharedString::from(format!(
                        "ob-primary-card-{}",
                        preset.preset_id
                    )))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap(px(12.))
                    .h_full()
                    .min_h(px(148.))
                    .rounded(px(SETTINGS_CARD_RADIUS))
                    .when_else(
                        is_conn,
                        |card| card.border_2().p(px(15.)),
                        |card| card.border_1().p(px(16.)),
                    )
                    .border_color(if is_conn {
                        rgb(p.status.good.color.rgb()).into()
                    } else {
                        surface_border(&p)
                    })
                    .bg(rgba_alpha(p.muted, 0.50))
                    .when_else(
                        is_conn
                            && preset.kind != ProviderKind::ManagedLocal
                            && preset.default_auth_mode != AuthMode::OAuth,
                        |card| card.cursor_default(),
                        |card| {
                            card.cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_preset_editor(preset, window, cx);
                                }))
                        },
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .child(logo_tile(preset.preset_id, preset.kind, &p))
                                    .when(is_conn, |row| {
                                        row.child(
                                            div()
                                                .px(px(8.))
                                                .py(px(2.))
                                                .rounded_full()
                                                .bg(rgba_alpha(
                                                    p.status.good.color,
                                                    p.status.good.background_alpha,
                                                ))
                                                .text_color(rgb(p.status.good.color.rgb()))
                                                .text_size(px(10.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(ui_text!(
                                                    "onboarding.providers.connected_badge"
                                                )),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.foreground.rgb()))
                                    .child((preset.name)()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(17.))
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child((preset.description)()),
                            ),
                    )
            }));

        let other_open = self.other_presets_open;
        let weak_other = cx.entity().downgrade();
        let other_list = reveal_lazy("ob-other-presets-reveal", other_open, move |_, cx| {
            weak_other
                .update(cx, |this, cx| {
                    let p = this.palette;
                    let hover = hover_bg(&p);
                    group_surface(&p)
                        .children(OTHER_PRESETS.into_iter().enumerate().map(|(i, preset)| {
                            let is_conn = preset.existing(&saved).is_some_and(preset_is_ready);
                            group_row(&p, i > 0)
                                .id(SharedString::from(format!(
                                    "ob-preset-row-{}",
                                    preset.preset_id
                                )))
                                .when(!is_conn, |row| {
                                    row.cursor_pointer().hover(move |s| s.bg(hover)).on_click(
                                        cx.listener(move |this, _, window, cx| {
                                            this.open_preset_editor(preset, window, cx);
                                        }),
                                    )
                                })
                                .child(logo_tile(preset.preset_id, preset.kind, &p))
                                .child(row_copy((preset.name)(), Some((preset.description)()), &p))
                                .child(if is_conn {
                                    div()
                                        .px(px(9.))
                                        .py(px(2.))
                                        .rounded_full()
                                        .bg(rgba_alpha(
                                            p.status.good.color,
                                            p.status.good.background_alpha,
                                        ))
                                        .text_color(rgb(p.status.good.color.rgb()))
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(ui_text!("onboarding.providers.connected_badge"))
                                        .into_any_element()
                                } else {
                                    div()
                                        .text_color(rgb(p.muted_foreground.rgb()))
                                        .child(icon(I::Plus, 15.))
                                        .into_any_element()
                                })
                        }))
                        .into_any_element()
                })
                .unwrap_or_else(|_| div().into_any_element())
        });

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .w_full()
            .child(primary_grid)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .items_start()
                    .child(
                        mumo_button(
                            "ob-other-presets-toggle",
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            &p,
                        )
                        .child(icon(
                            if other_open {
                                I::CaretDown
                            } else {
                                I::CaretRight
                            },
                            13.,
                        ))
                        .child(ui_text!("settings.providers.preset_choices.other_options"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.other_presets_open = !this.other_presets_open;
                            cx.notify();
                        })),
                    )
                    .child(div().w_full().child(other_list)),
            )
            .into_any_element()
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
        let root =
            std::env::temp_dir().join(format!("mumo-ob-oauth-file-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = AppPaths::new(root.join("config"), root.join("local"));
        let store = ProviderStore::new(&paths);

        let file = OnboardingView::build_oauth_provider_file(
            &store,
            "chatgpt-oauth",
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

        let _ = fs::remove_dir_all(&root);
    }
}
