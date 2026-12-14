mod fields;
mod oauth;
mod view;

use super::*;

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
            .map(|p| parse_kind(&p.kind))
            .or_else(|| preset.map(|p| p.kind))
            .unwrap_or(ProviderKind::OpenaiCompat);
        let logo_id = provider
            .as_ref()
            .map(|p| {
                p.extra
                    .get("presetId")
                    .and_then(Value::as_str)
                    .unwrap_or(&p.id)
                    .to_owned()
            })
            .or_else(|| preset.map(|p| p.preset_id.to_owned()))
            .unwrap_or_else(|| "gateway".into());
        let is_gateway = preset.map_or_else(
            || {
                logo_id == "gateway"
                    || (matches!(
                        kind,
                        ProviderKind::OpenaiCompat | ProviderKind::AnthropicCompat
                    ) && logo_id != "lmstudio")
            },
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
        let auth_mode = provider
            .as_ref()
            .map(|p| parse_auth_mode(p.extra.get("authMode")))
            .or_else(|| preset.map(|p| p.default_auth_mode))
            .unwrap_or_default();
        let header_name = provider
            .as_ref()
            .and_then(|p| p.extra.get("authHeaderName").and_then(Value::as_str))
            .unwrap_or("")
            .to_owned();
        let header_prefix = provider
            .as_ref()
            .and_then(|p| p.extra.get("authHeaderPrefix").and_then(Value::as_str))
            .unwrap_or("")
            .to_owned();
        let headers = provider
            .as_ref()
            .map(|p| pairs_from_value(p.extra.get("customHeaders")))
            .unwrap_or_default();
        let params = provider
            .as_ref()
            .map(|p| pairs_from_value(p.extra.get("queryParams")))
            .unwrap_or_default();
        let advanced_open = (auth_mode != AuthMode::Default && auth_mode != AuthMode::OAuth)
            || !headers.is_empty()
            || !params.is_empty();

        let name_input = cx.new(|cx| {
            let label = ui_text!("settings.providers.open_provider_editor.connection");
            let mut input = InputState::new(window, cx)
                .placeholder(label)
                .default_value(initial_name.clone());
            input.set_accessibility(
                gpui_kit::base::input::InputAccessibility::new(None).with_label(Some(label.into())),
            );
            input
        });
        let url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://api.example.com/v1")
                .default_value(initial_url)
        });
        let key_input = crate::components::SecretInput::new(key_placeholder(kind), window, cx);
        cx.observe(&name_input, |_, _, cx| cx.notify()).detach();
        let auth_header_name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("X-API-Key")
                .default_value(header_name)
        });
        let auth_header_prefix = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(ui_text!(
                    "settings.providers.open_provider_editor.placeholder"
                ))
                .default_value(header_prefix)
        });

        let custom_headers: Vec<PairInputRow> = headers
            .into_iter()
            .map(|pair| PairInputRow {
                name: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(ui_text!("settings.providers.open_provider_editor.header"))
                        .default_value(pair.name)
                }),
                value: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(ui_text!(
                            "settings.providers.open_provider_editor.placeholder_2"
                        ))
                        .default_value(pair.value)
                }),
            })
            .collect();
        let query_params: Vec<PairInputRow> = params
            .into_iter()
            .map(|pair| PairInputRow {
                name: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(ui_text!(
                            "settings.providers.open_provider_editor.placeholder_3"
                        ))
                        .default_value(pair.name)
                }),
                value: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(ui_text!(
                            "settings.providers.open_provider_editor.placeholder_2"
                        ))
                        .default_value(pair.value)
                }),
            })
            .collect();

        let model_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(ui_text!(
                "settings.providers.open_provider_editor.model_search"
            ))
        });
        cx.subscribe_in(&model_search, window, |_, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        let manual_model_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(ui_text!(
                "settings.providers.open_provider_editor.placeholder_4"
            ))
        });
        cx.subscribe_in(
            &manual_model_input,
            window,
            |this, state, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) && !state.read(cx).is_composing() {
                    this.submit_manual_model(cx);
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
            auth_mode,
            auth_header_name,
            auth_header_prefix,
            custom_headers,
            query_params,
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

    fn collect_pairs(rows: &[PairInputRow], cx: &gpui_kit::App) -> Vec<NameValuePair> {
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

    pub(in crate::settings) fn test_provider_editor(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = &self.providers.editor else {
            return;
        };
        if ed.busy {
            return;
        }
        let provider_id = ed
            .editing_id
            .clone()
            .unwrap_or_else(|| format!("draft-{}", Uuid::new_v4()));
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
        let custom_headers = Self::collect_pairs(&ed.custom_headers, cx);
        let query_params = Self::collect_pairs(&ed.query_params, cx);

        if base_url.is_empty() {
            self.error(
                ui_text!("settings.providers.test_provider_editor.url_input_required"),
                cx,
            );
            return;
        }

        let api_key_override = if !typed_key.is_empty() {
            Some(typed_key)
        } else {
            None
        };

        if let Some(ed) = &mut self.providers.editor {
            ed.set_busy(true, cx);
        }
        cx.notify();

        let input = FetchModelsInput {
            provider_id,
            kind,
            base_url,
            api_key_override,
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
                if let Some(ed) = &mut this.providers.editor {
                    ed.set_busy(false, cx);
                    match res {
                        Ok(result) if result.ok => this.status(result.message, cx),
                        Ok(result) => this.error(format_byok_error(&result.message), cx),
                        Err(err) => this.error(format_byok_error(&err), cx),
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
        let clean_url = ed.url_input.read(cx).value().trim().to_owned();
        let typed_key = ed.key_input.field().read(cx).value().trim().to_owned();
        let auth_mode = ed.auth_mode;
        let kind = ed.kind;
        let auth_header_name = {
            let s = ed.auth_header_name.read(cx).value().trim().to_owned();
            (!s.is_empty()).then_some(s)
        };
        let auth_header_prefix = {
            let s = ed.auth_header_prefix.read(cx).value().trim().to_owned();
            (!s.is_empty()).then_some(s)
        };
        let custom_headers = Self::collect_pairs(&ed.custom_headers, cx);
        let query_params = Self::collect_pairs(&ed.query_params, cx);
        let key_saved = ed.key_saved;
        let key_editing = ed.key_editing;
        let key_changed = ed.original_key.as_deref() != Some(typed_key.as_str());
        let editing_id = ed.editing_id.clone();
        let logo_id = ed.logo_id.clone();

        if clean_name.is_empty() {
            ed.name_input.focus_handle(cx).focus(window, cx);
            self.error(
                ui_text!("settings.providers.save_provider_editor.connection_input_required"),
                cx,
            );
            return;
        }
        if clean_url.is_empty() {
            ed.url_input.focus_handle(cx).focus(window, cx);
            self.error(
                ui_text!("settings.providers.test_provider_editor.url_input_required"),
                cx,
            );
            return;
        }
        if requires_api_key(kind, auth_mode) && typed_key.is_empty() && (!key_saved || key_editing)
        {
            ed.key_input.field().focus_handle(cx).focus(window, cx);
            self.error(
                ui_text!("settings.providers.save_provider_editor.api_key_input_required"),
                cx,
            );
            return;
        }

        let store = ProviderStore::new(&self.paths);
        let provider_id = match ProviderPreset::resolve_id(&store, &logo_id, editing_id.clone()) {
            Ok(id) => id,
            Err(message) => {
                self.error(message, cx);
                return;
            }
        };

        let previous = ed.saved_provider.clone();
        let mut file = previous.as_deref().cloned().unwrap_or_else(|| {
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
        if editing_id.is_none() {
            file.enabled = true;
            file.extra.insert("presetId".into(), Value::String(logo_id));
        }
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

        let field = ed.key_input.clone();
        ed.set_busy(true, cx);
        cx.notify();

        let settings = self.store.clone();
        let key_action = (!typed_key.is_empty() && key_changed).then_some(typed_key);
        let task = self.runtime.spawn_blocking(move || {
            let saved = key_saved || key_action.is_some();
            let updated = store.save_edit(&file, previous.as_deref(), true, || {
                settings.patch_with_cleanup(
                    |settings| {
                        let mut ids = str_array(settings.extra.get("providerIds"));
                        if !ids.contains(&file.id) {
                            ids.push(file.id.clone());
                            settings.extra.insert("providerIds".into(), json!(ids));
                        }
                    },
                    || {
                        if let Some(key) = key_action {
                            byok_store_api_key(&file.id, Some(&key))
                                .map_err(std::io::Error::other)?;
                        }
                        Ok(())
                    },
                )
            })?;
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
                        ed.scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
                        ed.name_input.focus_handle(cx).focus(window, cx);
                    }
                    if let Ok(Some((_, saved))) = &result {
                        ed.editing_id = Some(provider_id.clone());
                        ed.key_saved = *saved;
                        ed.reset_key_input(window, cx);
                    }
                }
                match result {
                    Err(err) => this.error(
                        ui_fmt!(
                            "settings.providers.save_provider_editor.save_error",
                            err = err
                        ),
                        cx,
                    ),
                    Ok(None) => this.error(
                        ui_text!("settings.providers.save_provider_editor.duplicate_name"),
                        cx,
                    ),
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
            &self.auth_header_name,
            &self.auth_header_prefix,
        ] {
            input.update(cx, |state, cx| state.set_disabled(busy, cx));
        }
        for row in self.custom_headers.iter().chain(self.query_params.iter()) {
            row.name
                .update(cx, |state, cx| state.set_disabled(busy, cx));
            row.value
                .update(cx, |state, cx| state.set_disabled(busy, cx));
        }
    }

    fn reset_key_input(&mut self, window: &mut Window, cx: &mut Context<SettingsView>) {
        self.key_editing = false;
        self.original_key = None;
        self.key_input.field().update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.set_masked(true, window, cx);
        });
    }
}
