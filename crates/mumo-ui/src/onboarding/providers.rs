use crate::components::input::InputLabelExt as _;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::components::provider_options::{
    GATEWAY_KINDS, ProviderOptions, ProviderValues, requires_api_key,
};
mod fields;
mod oauth;
mod view;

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
        types::{AuthMode, ByokErrorKind, ProviderKind, ProviderTransport},
    },
    paths::AppPaths,
    storage::{ProviderConnectionStatus, ProviderFile, ProviderStore, SettingsFile, SettingsStore},
};

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, SelectOption,
        button::row_button,
        grouped_card::GroupedCardRow,
        local_models::{LocalModelHost, LocalModelsState, LocalPage},
        mumo_button, mumo_select,
        reveal::reveal_lazy,
    },
    motion::rgba_alpha,
    providers::{
        ConnectionFieldError, Draft, OTHER_PRESETS, PRIMARY_PRESETS, ProviderPreset, SetupMode,
        api_key_guide, format_byok_error, key_placeholder, mark_chatgpt_welcome, option_values,
        register_provider_id, render_api_key_guide, render_chatgpt_sign_in_button,
        render_chatgpt_usage_banner, render_chatgpt_welcome,
    },
    settings::{
        SettingsChange,
        parts::{
            field_label, group_row, group_surface, input_shell, logo_tile, row_copy, surface_border,
        },
    },
    turn_config::{local_model_label, merge_discovered_models},
};

use super::{OnboardingView, Step};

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
    previous: Option<ProviderFile>,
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
        ProviderPreset::by_id(&self.preset_id).is_some_and(|preset| preset.is_local_server)
    }

    fn focus(&self, window: &mut Window, cx: &mut Context<OnboardingView>) {
        let input = if self.is_gateway {
            &self.name_input
        } else if self.is_local_server() {
            &self.url_input
        } else if self.options.shows_key() {
            self.key_input.field()
        } else {
            return;
        };
        input.focus_handle(cx).focus(window, cx);
    }

    pub(super) fn set_inputs_disabled(&self, disabled: bool, cx: &mut Context<OnboardingView>) {
        for input in [&self.name_input, &self.url_input, self.key_input.field()] {
            input.update(cx, |state, cx| state.set_disabled(disabled, cx));
        }
        self.options.set_disabled(disabled, cx);
    }
}

impl LocalModelHost for OnboardingView {
    const QUEUE_ONLY: bool = true;

    fn confirm_local_variant(&mut self, cx: &mut Context<Self>) {
        self.queue_local_variant(cx);
    }

    fn planned_file(&self, repo: &str) -> Option<String> {
        self.local_plan
            .pending()
            .find(|(repository, _)| repository.repo.eq_ignore_ascii_case(repo))
            .map(|(_, variant)| variant.file.clone())
    }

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
        let local = self
            .local_setup
            .as_ref()
            .map(|state| state.installed.clone());
        self.refresh_catalog(local, true, cx);
        cx.emit(super::OnboardingEvent::Changed(SettingsChange::Providers));
        Ok(())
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
        self.start_local_transition(cx);
    }
}

#[derive(Clone)]
pub(super) struct PendingProvider {
    pub(super) file: ProviderFile,
    previous: Option<ProviderFile>,
    key: Option<String>,
}

impl PendingProvider {
    pub(super) fn from_saved_for_model_retry(file: &ProviderFile) -> Self {
        Self {
            file: file.clone(),
            previous: Some(file.clone()),
            key: None,
        }
    }

    pub(super) fn can_retry_models(&self) -> bool {
        self.file.enabled
            && ProviderTransport::from_file(&self.file).is_some_and(|transport| {
                transport.kind != ProviderKind::ManagedLocal
                    && (transport.auth_mode == AuthMode::None
                        || (transport.auth_mode != AuthMode::OAuth
                            && self.key.as_ref().is_some_and(|key| !key.trim().is_empty()))
                        || self
                            .previous
                            .as_ref()
                            .and_then(ProviderTransport::from_file)
                            .as_ref()
                            == Some(&transport))
            })
    }

    pub(super) async fn retry_models(&mut self, paths: &AppPaths) -> Result<(), String> {
        if !self.can_retry_models() {
            return Err(ui_text!("settings.providers.refresh.connection_auth_error").to_owned());
        }
        if let Some(previous) = &self.previous {
            // Retry only the same saved connection that supplied the credentials.
            ProviderStore::new(paths)
                .check_current(previous)
                .map_err(|err| err.to_string())?;
        }
        self.fetch_models().await
    }

    async fn fetch_models(&mut self) -> Result<(), String> {
        let input = ProviderTransport::from_file(&self.file)
            .ok_or_else(|| ui_text!("settings.providers.refresh.connection_auth_error").to_owned())?
            .fetch_models_input(self.key.clone());
        let fetched = byok_fetch_models(input).await;
        self.file.models = merge_discovered_models(&self.file.models, fetched)?;
        let fetched_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        self.file.record_connection_result(Some(fetched_at));
        Ok(())
    }

    pub(super) fn commit(
        &self,
        paths: &AppPaths,
        settings: &SettingsStore,
        edit: impl FnOnce(&mut SettingsFile),
    ) -> std::io::Result<()> {
        ProviderStore::new(paths).save_edit(&self.file, self.previous.as_ref(), false, || {
            settings.patch_with_cleanup(
                |settings| {
                    register_provider_id(settings, &self.file.id);
                    if self.file.auth_mode() == Some(AuthMode::OAuth) {
                        mark_chatgpt_welcome(settings);
                    }
                    edit(settings);
                },
                || {
                    if let Some(key) = self.key.as_deref() {
                        byok_store_api_key(&self.file.id, Some(key))
                            .map_err(std::io::Error::other)?;
                    }
                    Ok(())
                },
            )
        })?;
        Ok(())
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

    pub(super) fn selected_provider_is_local(&self) -> bool {
        self.selected_preset
            .and_then(ProviderPreset::by_id)
            .is_some_and(|preset| preset.kind == ProviderKind::ManagedLocal)
    }

    fn select_preset(&mut self, preset: ProviderPreset, cx: &mut Context<Self>) {
        if self.is_any_busy() || self.selected_preset == Some(preset.preset_id) {
            return;
        }
        if self.selected_provider_is_local() && preset.kind != ProviderKind::ManagedLocal {
            self.local_plan.clear();
        }
        if self.pending_provider.take().is_some() {
            self.refresh_catalog(None, false, cx);
        }
        self.selected_preset = Some(preset.preset_id);
        self.toast.change_screen();
        cx.notify();
    }

    pub(super) fn suspend_provider_editor(&mut self) {
        if let Some(editor) = self.editor.take() {
            self.suspended_provider_editors
                .insert(editor.preset_id.clone(), editor);
        }
    }

    pub(super) fn open_selected_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(preset) = self.selected_preset.and_then(ProviderPreset::by_id) {
            self.open_preset_editor(preset, window, cx);
        }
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
        self.local_setup = None;
        if let Some(editor) = self.suspended_provider_editors.remove(preset.preset_id) {
            editor.focus(window, cx);
            self.editor = Some(editor);
            self.start_local_transition(cx);
            return;
        }
        let Some(catalog) = &self.catalog else {
            return;
        };
        let existing = preset.existing(&catalog.providers);
        let preset_name = (preset.name)().to_owned();
        let name = existing.map_or(&preset_name, |file| &file.name);
        let url = existing.map_or(preset.default_url, |file| file.base_url.as_str());
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .input_label(ui_text!("settings.providers.fields.display_name"))
                .default_value(name.clone())
        });
        let url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .input_label(ui_text!("settings.providers.form.url"))
                .default_value(url.to_owned())
        });
        let key_input =
            crate::components::SecretInput::new(key_placeholder(preset.kind), window, cx);
        let (auth_mode, values) = existing
            .filter(|_| preset.default_auth_mode != AuthMode::OAuth)
            .and_then(option_values)
            .unwrap_or_else(|| (preset.default_auth_mode, ProviderValues::default()));
        let advanced_open = !matches!(auth_mode, AuthMode::Default | AuthMode::OAuth)
            || !values.custom_headers.is_empty()
            || !values.query_params.is_empty();
        let options = ProviderOptions::new(auth_mode, values, key_input.clone(), window, cx);
        if preset.is_gateway {
            name_input.focus_handle(cx).focus(window, cx);
        } else if preset.is_local_server {
            url_input.focus_handle(cx).focus(window, cx);
        } else if !matches!(auth_mode, AuthMode::None | AuthMode::OAuth) {
            key_input.field().focus_handle(cx).focus(window, cx);
        }

        let saved_provider_id = existing.map(|file| file.id.clone());
        let mut oauth_status = OAuthStatus::default();
        let mut models_fetch_failed = false;
        if preset.default_auth_mode == AuthMode::OAuth
            && let Some(existing) = existing
        {
            models_fetch_failed = existing.models.is_empty()
                || existing.connection_status() == Some(ProviderConnectionStatus::Failed);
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
            options,
            advanced_open,
            key_guide_open: false,
            testing: false,
            saving: false,
            previous: existing.cloned(),
            oauth_status,
            oauth_signing_in: false,
            models_fetch_failed,
            usage_limit_reached: false,
            saved_provider_id,
        });
        self.start_local_transition(cx);
    }

    pub(super) fn open_local_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = if let Some(local) = self
            .catalog
            .as_ref()
            .and_then(|catalog| catalog.local.as_ref())
        {
            LocalModelsState::from_installed(local.clone(), window, cx)
        } else {
            match LocalModelsState::new(&self.paths, window, cx) {
                Ok(state) => state,
                Err(error) => {
                    self.show_error(error, cx);
                    return;
                }
            }
        };
        self.local_setup = Some(state);
        if !self.translation_selected()
            && let Some(id) = self
                .local_setup
                .as_ref()
                .and_then(|state| state.installed.first())
                .map(|model| model.id.clone())
        {
            self.choose_installed_local(&id, cx);
        }
        self.focus.focus(window, cx);
        self.start_local_transition(cx);
    }

    fn start_local_transition(&mut self, cx: &mut Context<Self>) {
        self.toast.change_screen();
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
            self.start_local_transition(cx);
        } else {
            self.navigate_local(LocalPage::Library, window, cx);
        }
    }

    fn provider_field_error(
        &mut self,
        error: ConnectionFieldError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ed) = &mut self.editor else { return };
        let field = match error {
            ConnectionFieldError::Url | ConnectionFieldError::InvalidUrl => {
                ed.advanced_open |= !ed.is_gateway && !ed.is_local_server();
                ed.url_input.clone()
            }
            ConnectionFieldError::ApiKey | ConnectionFieldError::RejectedKey => {
                ed.advanced_open |= ed.is_local_server();
                ed.key_input.field().clone()
            }
        };
        self.show_error(error.message(), cx);
        self.validation
            .mark(&field, &self.scroll, window, cx, |view| {
                view.validation = Default::default();
                view.toast.message = None;
            });
    }

    pub(super) fn test_onboarding_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.editor else {
            return;
        };
        if ed.is_busy() {
            return;
        }
        let draft = Draft::read(ed.kind, &ed.url_input, &ed.key_input, &ed.options, cx);
        let input = match draft.test_input(ed.saved_provider_id.as_deref(), ed.previous.is_some()) {
            Ok(input) => input,
            Err(error) => {
                self.provider_field_error(error, window, cx);
                return;
            }
        };
        ed.testing = true;
        ed.set_inputs_disabled(true, cx);
        cx.notify();

        let request_screen = self.toast.screen;
        let task = self
            .runtime
            .spawn(async move { byok_test_connection(input).await });
        cx.spawn_in(window, async move |weak, cx| {
            let res = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update_in(cx, |this, window, cx| {
                if this.toast.screen != request_screen {
                    return;
                }
                let Some(ed) = &mut this.editor else {
                    return;
                };
                ed.testing = false;
                ed.set_inputs_disabled(ed.is_busy(), cx);
                let error = match res {
                    Ok(result) if result.ok => {
                        this.show_status(result.message, cx);
                        return;
                    }
                    Ok(result) => result.message,
                    Err(err) => err,
                };
                if ByokErrorKind::classify(&error) == ByokErrorKind::ApiKeyRejected
                    && ed.options.shows_key()
                {
                    this.provider_field_error(ConnectionFieldError::RejectedKey, window, cx);
                } else {
                    this.show_error(format_byok_error(&error), cx);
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
        let name = ed.name_input.read(cx).value().trim().to_owned();
        let name = if name.is_empty() {
            ed.preset_name.clone()
        } else {
            name
        };
        let draft = Draft::read(ed.kind, &ed.url_input, &ed.key_input, &ed.options, cx);
        if let Err(missing) = draft.validate(ed.previous.is_some()) {
            self.provider_field_error(missing, window, cx);
            return;
        }
        let uses_oauth = ed.options.auth_mode == AuthMode::OAuth;
        if uses_oauth && (!ed.oauth_status.connected || ed.oauth_status.needs_reauth) {
            self.show_error(ui_text!("onboarding.providers.sign_in_required"), cx);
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
        ed.saved_provider_id = Some(provider_id.clone());
        let (file, key) = draft.into_edit(
            &provider_id,
            name,
            &ed.preset_id,
            ed.previous.as_ref(),
            SetupMode::Onboarding,
        );
        let mut pending = PendingProvider {
            file,
            previous: ed.previous.clone(),
            key: if uses_oauth { None } else { key },
        };
        ed.saving = true;
        ed.set_inputs_disabled(true, cx);
        cx.notify();

        let task = self.runtime.spawn(async move {
            pending.fetch_models().await?;
            Ok::<_, String>(pending)
        });
        cx.spawn_in(window, async move |weak, cx| {
            let outcome = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update_in(cx, |this, window, cx| {
                let Some(ed) = this.editor.as_mut() else {
                    return;
                };
                ed.saving = false;
                ed.set_inputs_disabled(ed.is_busy(), cx);
                match outcome {
                    Ok(pending) => {
                        ed.models_fetch_failed = false;
                        ed.usage_limit_reached = false;
                        this.pending_provider = Some(pending);
                        this.refresh_catalog(None, true, cx);
                        this.go_to_step(Step::Models, window, cx);
                    }
                    Err(err) => {
                        let kind = ByokErrorKind::classify(&err);
                        ed.models_fetch_failed = true;
                        ed.usage_limit_reached = kind == ByokErrorKind::ChatGptUsageLimitReached;
                        if kind == ByokErrorKind::ApiKeyRejected && ed.options.shows_key() {
                            this.provider_field_error(
                                ConnectionFieldError::RejectedKey,
                                window,
                                cx,
                            );
                            return;
                        }
                        if kind == ByokErrorKind::OAuthReauthRequired {
                            ed.oauth_status.connected = false;
                        }
                        this.show_error(
                            ui_fmt!(
                                "onboarding.providers.fetch_failed",
                                err = format_byok_error(&err)
                            ),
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
