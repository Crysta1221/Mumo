use crate::components::provider_options::{GATEWAY_KINDS, ProviderOptions, ProviderValues};
mod fields;
mod oauth;
mod view;

use std::sync::Arc;

use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, Focusable as _, FontWeight,
    InteractiveElement, IntoElement, ParentElement, SharedString, Styled, Window,
    base::input::{Input, InputState},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    byok::{
        keys::byok_store_api_key,
        models::{byok_fetch_models, byok_test_connection},
        oauth::{OAuthStatus, sign_out_chatgpt_oauth, start_chatgpt_oauth},
        types::{
            AuthMode, ByokErrorKind, FetchModelsInput, OPENAI_OFFICIAL_BASE_URL, ProviderKind,
        },
    },
    paths::AppPaths,
    storage::{ProviderFile, ProviderStore},
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, SelectOption,
        button::row_button,
        grouped_card::GroupedCardRow,
        local_models::{LocalModelHost, LocalModelsState, LocalPage, installed_count},
        mumo_button, mumo_select,
        reveal::reveal_lazy,
    },
    motion::rgba_alpha,
    settings::{
        OTHER_PRESETS, PRIMARY_PRESETS, ProviderPreset, SettingsChange, api_key_guide,
        format_byok_error, mark_chatgpt_welcome,
        parts::{
            SETTINGS_CARD_RADIUS, field_label, group_row, group_surface, input_shell, logo_tile,
            row_copy, surface_border,
        },
        render_api_key_guide, render_chatgpt_sign_in_button, render_chatgpt_usage_banner,
        render_chatgpt_welcome, requires_api_key,
    },
    turn_config::{fetch_models_input, local_model_label, merge_discovered_models},
};

use super::{OnboardingView, Step};

fn kind_key(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::OpenaiCompat => "openai_compat",
        ProviderKind::AnthropicCompat => "anthropic_compat",
        ProviderKind::Gemini => "gemini",
        ProviderKind::Ollama => "ollama",
        _ => "openai_compat",
    }
}

pub(super) struct OnboardingProviderEditor {
    pub(super) preset_id: String,
    pub(super) preset_name: String,
    pub(super) is_gateway: bool,
    pub(super) kind: ProviderKind,
    pub(super) name_input: Entity<InputState>,
    pub(super) url_input: Entity<InputState>,
    pub(super) key_input: crate::components::SecretInput,
    pub(super) options: ProviderOptions,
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

    pub(super) fn can_retry_fetch(&self) -> bool {
        self.models_fetch_failed && self.saved_provider_id.is_some()
    }

    pub(super) fn is_chatgpt_oauth(&self) -> bool {
        self.options.is_chatgpt_oauth(self.is_gateway)
    }

    fn is_local_server(&self) -> bool {
        self.preset_id == "ollama" || self.preset_id == "lmstudio"
    }

    pub(super) fn set_inputs_disabled(&self, disabled: bool, cx: &mut Context<OnboardingView>) {
        for input in [&self.name_input, &self.url_input, self.key_input.field()] {
            input.update(cx, |state, cx| state.set_disabled(disabled, cx));
        }
        self.options.set_disabled(disabled, cx);
    }
}

impl LocalModelHost for OnboardingView {
    fn local_state(&mut self) -> Option<&mut LocalModelsState> {
        self.local_setup.as_mut()
    }

    fn local_runtime(&self) -> tokio::runtime::Handle {
        self.runtime.clone()
    }

    fn local_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.show_error(message, cx);
    }

    fn local_paths(&self) -> &AppPaths {
        &self.paths
    }

    fn local_status(&mut self, message: String, cx: &mut Context<Self>) {
        self.show_status(message, cx);
    }

    fn local_model_installed(&mut self, _id: &str, cx: &mut Context<Self>) -> std::io::Result<()> {
        let assignment = self.save_default_roles(true);
        cx.emit(super::OnboardingEvent::Changed(SettingsChange::Providers));
        cx.emit(super::OnboardingEvent::Changed(SettingsChange::Models));
        assignment.map(|_| ())
    }

    fn navigate_local(&mut self, page: LocalPage, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = &mut self.local_setup else {
            return;
        };
        if state.dialog_open() || state.page == page {
            return;
        }
        state.navigate(page);
        if page == LocalPage::HuggingFace {
            state.repo_input.focus_handle(cx).focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        self.start_local_transition(page != LocalPage::Library, cx);
    }
}

enum OnboardingSaveOutcome {
    Success,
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
        if self.is_any_busy() {
            return;
        }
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
        let options = ProviderOptions::new(
            preset.default_auth_mode,
            ProviderValues::default(),
            window,
            cx,
        );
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

        self.toast.change_screen();
        self.editor = Some(OnboardingProviderEditor {
            preset_id: preset.preset_id.to_owned(),
            preset_name,
            is_gateway: preset.is_gateway,
            kind: preset.kind,
            name_input,
            url_input,
            key_input,
            options,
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
        let state = match LocalModelsState::new(&self.paths, window, cx) {
            Ok(state) => state,
            Err(error) => {
                self.show_error(error, cx);
                return;
            }
        };
        self.local_setup = Some(state);
        self.focus.focus(window, cx);
        self.start_local_transition(true, cx);
    }

    fn start_local_transition(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.toast.change_screen();
        self.step_dir = if forward { 1. } else { -1. };
        self.step_started_at = Some(std::time::Instant::now());
        self.scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
        cx.notify();
    }

    pub(super) fn back_from_local_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(local) = &mut self.local_setup else {
            return;
        };
        if local.dismiss(cx) {
            cx.notify();
            return;
        }
        if local.page == LocalPage::Library {
            self.local_setup = None;
            self.focus.focus(window, cx);
            self.start_local_transition(false, cx);
        } else {
            self.navigate_local(LocalPage::Library, window, cx);
        }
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
        let auth_mode = ed.options.auth_mode;
        let ProviderValues {
            auth_header_name,
            auth_header_prefix,
            custom_headers,
            query_params,
        } = ed.options.values(cx);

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
        let request_screen = self.toast.screen;
        let task = self
            .runtime
            .spawn(async move { byok_test_connection(input).await });
        cx.spawn(async move |weak, cx| {
            let res = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                if this.toast.screen != request_screen {
                    return;
                }
                let Some(ed) = &mut this.editor else {
                    return;
                };
                ed.testing = false;
                ed.set_inputs_disabled(ed.is_busy(), cx);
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
        if ed.options.auth_mode == AuthMode::OAuth && !ed.oauth_status.connected {
            self.show_error(ui_text!("onboarding.providers.sign_in_required"), cx);
            return;
        }
        let typed_key = ed.key_input.field().read(cx).value().trim().to_owned();
        if requires_api_key(ed.kind, ed.options.auth_mode) && typed_key.is_empty() && !ed.key_saved
        {
            ed.key_input.field().focus_handle(cx).focus(window, cx);
            self.show_error(
                ui_text!("settings.providers.save_provider_editor.api_key_input_required"),
                cx,
            );
            return;
        }

        let auth_mode = ed.options.auth_mode;
        let kind = ed.kind;
        let preset_id = ed.preset_id.clone();
        let ProviderValues {
            auth_header_name,
            auth_header_prefix,
            custom_headers,
            query_params,
        } = ed.options.values(cx);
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
        file.name = clean_name;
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

            match merge_discovered_models(&file.models, byok_fetch_models(input).await) {
                Ok(fetched) => {
                    file.models = fetched;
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
                    OnboardingSaveOutcome::Success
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
                    OnboardingSaveOutcome::Success => {
                        cx.emit(super::OnboardingEvent::Changed(SettingsChange::Providers));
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
mod tests;
