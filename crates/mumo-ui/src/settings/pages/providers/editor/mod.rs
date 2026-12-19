mod fields;
mod oauth;
mod view;

use super::*;
use crate::components::input::InputLabelExt as _;

impl SettingsView {
    pub(in crate::settings) fn open_provider_preset(
        &mut self,
        preset: ProviderPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if preset.kind == ProviderKind::ManagedLocal {
            self.open_local_models(window, cx);
            return;
        }
        self.open_provider_editor(None, Some(preset), window, cx);
    }

    pub(in crate::settings) fn open_provider_editor(
        &mut self,
        provider: Option<ProviderFile>,
        preset: Option<ProviderPreset>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = provider
            .as_ref()
            .map(|p| p.kind().unwrap_or(ProviderKind::OpenaiCompat))
            .or_else(|| preset.map(|p| p.kind))
            .unwrap_or(ProviderKind::OpenaiCompat);
        let logo_id = provider
            .as_ref()
            .map(|p| p.preset_id().unwrap_or(&p.id).to_owned())
            .or_else(|| preset.map(|p| p.preset_id.to_owned()))
            .unwrap_or_else(|| "gateway".into());
        let is_gateway = preset.map_or_else(
            || presets::saved_is_gateway(&logo_id, kind),
            |preset| preset.is_gateway,
        );
        let initial_name = provider
            .as_ref()
            .map(|p| p.name.clone())
            .or_else(|| preset.map(|p| (p.name)().to_owned()))
            .unwrap_or_default();
        let initial_url = provider
            .as_ref()
            .map(|p| p.base_url.clone())
            .or_else(|| preset.map(|p| p.default_url.to_owned()))
            .unwrap_or_default();
        let (auth_mode, values) = provider
            .as_ref()
            .and_then(option_values)
            .unwrap_or_else(|| {
                (
                    preset.map(|p| p.default_auth_mode).unwrap_or_default(),
                    ProviderValues::default(),
                )
            });
        let advanced_open = (auth_mode != AuthMode::Default && auth_mode != AuthMode::OAuth)
            || !values.custom_headers.is_empty()
            || !values.query_params.is_empty();

        let name_input = cx.new(|cx| {
            let label = ui_text!("settings.providers.fields.display_name");
            let mut input = InputState::new(window, cx)
                .placeholder(label)
                .default_value(initial_name.clone());
            input.set_accessibility(
                gpui_kit::base::input::InputAccessibility::new(Some(gpui_kit::Role::TextInput))
                    .with_label(Some(label.into())),
            );
            input
        });
        let url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .input_label(ui_text!("settings.providers.form.url"))
                .placeholder("https://api.example.com/v1")
                .default_value(initial_url)
        });
        let key_input = crate::components::SecretInput::new(key_placeholder(kind), window, cx);
        cx.observe(&name_input, |_, _, cx| cx.notify()).detach();
        let options = ProviderOptions::new(auth_mode, values, key_input.clone(), window, cx);
        let model_search = cx.new(|cx| {
            InputState::new(window, cx)
                .input_label(ui_text!("settings.providers.models.search_placeholder"))
                .placeholder(ui_text!("settings.providers.models.search_placeholder"))
        });
        cx.subscribe_in(&model_search, window, |_, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        let manual_model_input = cx.new(|cx| {
            InputState::new(window, cx)
                .input_label(ui_text!("settings.providers.models.manual_id"))
                .placeholder(ui_text!("settings.providers.models.manual_id_placeholder"))
        });
        cx.subscribe_in(
            &manual_model_input,
            window,
            |this, state, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) && !state.read(cx).is_composing() {
                    this.submit_manual_model(window, cx);
                }
            },
        )
        .detach();

        let model_catalog = provider
            .as_ref()
            .map(|provider| models::ModelCatalog::new(provider, &HashMap::new()));
        let initial_enabled = model_catalog
            .as_ref()
            .map_or_else(HashMap::new, |catalog| catalog.initial_enabled());

        let editing_id = provider.as_ref().map(|p| p.id.clone());
        let key_saved = editing_id
            .as_ref()
            .and_then(|id| self.providers.has_key.get(id).copied())
            .unwrap_or(false);

        if provider.is_none() && !matches!(auth_mode, AuthMode::None | AuthMode::OAuth) {
            key_input.field().focus_handle(cx).focus(window, cx);
        } else if auth_mode != AuthMode::OAuth {
            name_input.focus_handle(cx).focus(window, cx);
        }
        if preset.is_none() {
            self.providers.choosing_preset = false;
        }
        let field = key_input.clone();
        self.providers.editor = Some(ProviderEditorState {
            editing_id: editing_id.clone(),
            saved_provider: provider.map(Arc::new),
            model_catalog: model_catalog.into(),
            logo_id,
            preset_name: preset.map_or_else(|| initial_name.clone(), |p| (p.name)().to_owned()),
            is_gateway,
            kind,
            name_input,
            url_input,
            key_input,
            options,
            advanced_open,
            key_guide_open: false,
            key_saved,
            oauth_status: OAuthStatus::default(),
            oauth_signing_in: false,
            models_fetch_failed: false,
            usage_limit_reached: false,
            key_editing: false,
            original_key: None,
            busy: false,
            confirm_delete_provider: false,
            confirm_delete_key: false,
            scroll: ScrollHandle::new(),
            model_search,
            adding_model: false,
            manual_model_input,
            deleting_model: None,
            initial_enabled,
        });

        if let Some(id) = editing_id {
            let key_id = id.clone();
            let task = self.runtime.spawn(async move {
                if auth_mode == AuthMode::OAuth {
                    let oauth = get_oauth_status(&key_id)?.unwrap_or_default();
                    Ok::<_, String>((false, oauth))
                } else {
                    Ok((byok_has_api_key(key_id).await?, OAuthStatus::default()))
                }
            });
            cx.spawn(async move |weak, cx| {
                let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
                let _ = weak.update(cx, |this, cx| {
                    let Some(ed) = this
                        .providers
                        .editor
                        .as_mut()
                        .filter(|ed| ed.key_input == field && !ed.busy)
                    else {
                        return;
                    };
                    let (has, oauth) = match result {
                        Ok(values) => values,
                        Err(err) => {
                            this.error(format_byok_error(&err), cx);
                            return;
                        }
                    };
                    this.providers
                        .oauth_connected
                        .insert(id.clone(), oauth.connected);
                    this.providers
                        .oauth_reauth
                        .insert(id.clone(), oauth.needs_reauth);
                    ed.key_saved = has;
                    ed.oauth_status = oauth;
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn provider_field_error(
        &mut self,
        error: ConnectionFieldError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ed) = &mut self.providers.editor else {
            return;
        };
        let field = match error {
            ConnectionFieldError::Url | ConnectionFieldError::InvalidUrl => ed.url_input.clone(),
            ConnectionFieldError::ApiKey | ConnectionFieldError::RejectedKey => {
                ed.key_input.field().clone()
            }
        };
        let scroll = ed.scroll.clone();
        self.field_error(field, scroll, error.message(), window, cx);
    }

    pub(in crate::settings) fn test_provider_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ed) = &self.providers.editor else {
            return;
        };
        if ed.busy {
            return;
        }
        let draft = Draft::read(ed.kind, &ed.url_input, &ed.key_input, &ed.options, cx);
        let input =
            match draft.test_input(ed.editing_id.as_deref(), ed.key_saved && !ed.key_editing) {
                Ok(input) => input,
                Err(error) => {
                    self.provider_field_error(error, window, cx);
                    return;
                }
            };
        let field = ed.key_input.clone();
        if let Some(ed) = &mut self.providers.editor {
            ed.set_busy(true, cx);
        }
        cx.notify();
        let task = self
            .runtime
            .spawn(async move { byok_test_connection(input).await });
        cx.spawn_in(window, async move |weak, cx| {
            let res = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update_in(cx, |this, window, cx| {
                if let Some(ed) = this
                    .providers
                    .editor
                    .as_mut()
                    .filter(|ed| ed.key_input == field)
                {
                    ed.set_busy(false, cx);
                    let error = match res {
                        Ok(result) if result.ok => {
                            this.status(result.message, cx);
                            return;
                        }
                        Ok(result) => result.message,
                        Err(err) => err,
                    };
                    if ByokErrorKind::classify(&error) == ByokErrorKind::ApiKeyRejected
                        && ed.options.shows_key()
                        && (!ed.key_saved || ed.key_editing)
                    {
                        this.provider_field_error(ConnectionFieldError::RejectedKey, window, cx);
                    } else {
                        this.error(format_byok_error(&error), cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::settings) fn save_provider_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ed) = &mut self.providers.editor else {
            return;
        };
        if ed.busy {
            return;
        }
        let clean_name = ed.name_input.read(cx).value().trim().to_owned();
        let draft = Draft::read(ed.kind, &ed.url_input, &ed.key_input, &ed.options, cx);
        let key_saved = ed.key_saved;
        let editing_id = ed.editing_id.clone();
        let logo_id = ed.logo_id.clone();

        if clean_name.is_empty() {
            let (name, scroll) = (ed.name_input.clone(), ed.scroll.clone());
            self.field_error(
                name,
                scroll,
                ui_text!("settings.providers.validation.connection_input_required"),
                window,
                cx,
            );
            return;
        }
        if let Err(missing) = draft.validate(key_saved && !ed.key_editing) {
            self.provider_field_error(missing, window, cx);
            return;
        }

        let store = ProviderStore::new(&self.paths);
        let provider_id = match ProviderPreset::resolve_id(&store, &logo_id, editing_id) {
            Ok(id) => id,
            Err(message) => {
                self.error(message, cx);
                return;
            }
        };

        let previous = ed.saved_provider.clone();
        let (file, key) = draft.into_edit(
            &provider_id,
            clean_name,
            &logo_id,
            previous.as_deref(),
            SetupMode::Settings,
        );
        let key_action = key.filter(|key| ed.original_key.as_ref() != Some(key));
        let field = ed.key_input.clone();
        ed.set_busy(true, cx);
        cx.notify();

        let settings = self.store.clone();
        let task = self.runtime.spawn_blocking(move || {
            let saved = key_saved || key_action.is_some();
            let updated = save_edit(
                &store,
                &settings,
                &file,
                previous.as_deref(),
                key_action,
                SetupMode::Settings,
            )?;
            Ok::<_, std::io::Error>(updated.then_some((file, saved)))
        });
        cx.spawn_in(window, async move |weak, cx| {
            let result = task
                .await
                .unwrap_or_else(|err| Err(std::io::Error::other(err)));
            let _ = weak.update_in(cx, |this, window, cx| {
                let editor = this
                    .providers
                    .editor
                    .as_mut()
                    .filter(|ed| ed.key_input == field);
                if let Some(ed) = editor {
                    ed.set_busy(false, cx);
                    if matches!(result, Ok(None)) {
                        let (name, scroll) = (ed.name_input.clone(), ed.scroll.clone());
                        this.field_error(
                            name,
                            scroll,
                            ui_text!("settings.providers.validation.duplicate_name"),
                            window,
                            cx,
                        );
                        return;
                    }
                    if let Ok(Some((_, saved))) = &result {
                        ed.editing_id = Some(provider_id.clone());
                        ed.key_saved = *saved;
                        ed.reset_key_input(window, cx);
                    }
                }
                match result {
                    Err(err) => this.error(
                        ui_fmt!("settings.providers.validation.save_error", err = err),
                        cx,
                    ),
                    Ok(None) => {
                        this.error(ui_text!("settings.providers.validation.duplicate_name"), cx)
                    }
                    Ok(Some((file, saved))) => {
                        this.providers.has_key.insert(provider_id.clone(), saved);
                        this.sync_provider_editor(file);
                        cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                        this.refresh_provider(&provider_id, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn edit_provider_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.providers.editor else {
            return;
        };
        let Some(id) = ed.editing_id.clone().filter(|_| !ed.busy && ed.key_saved) else {
            return;
        };
        ed.set_busy(true, cx);
        let field = ed.key_input.field().clone();
        let task = self.runtime.spawn(byok_read_api_key(id));
        cx.notify();
        cx.spawn_in(window, async move |weak, cx| {
            let result = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update_in(cx, |this, window, cx| {
                let Some(ed) = this
                    .providers
                    .editor
                    .as_mut()
                    .filter(|ed| ed.key_input.field() == &field)
                else {
                    return;
                };
                ed.set_busy(false, cx);
                ed.key_editing = true;
                match result {
                    Ok(key) => {
                        field.update(cx, |input, cx| {
                            input.set_value(key.as_deref().unwrap_or_default(), window, cx);
                        });
                        ed.original_key = key;
                    }
                    Err(err) => this.error(format_byok_error(&err), cx),
                }
                field.focus_handle(cx).focus(window, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

impl ProviderEditorState {
    pub(super) fn set_busy(&mut self, busy: bool, cx: &mut Context<SettingsView>) {
        self.busy = busy;
        for input in [
            &self.name_input,
            &self.url_input,
            self.key_input.field(),
            &self.model_search,
            &self.manual_model_input,
        ] {
            input.update(cx, |state, cx| state.set_disabled(busy, cx));
        }
        self.options.set_disabled(busy, cx);
    }

    fn reset_key_input(&mut self, window: &mut Window, cx: &mut Context<SettingsView>) {
        self.key_editing = false;
        self.original_key = None;
        self.key_input.clear(window, cx);
    }
}
