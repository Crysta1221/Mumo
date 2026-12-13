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
        let key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(key_placeholder(kind))
                .masked(true)
        });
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
            key_input.focus_handle(cx).focus(window, cx);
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
            reveal_key: false,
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
        let typed_key = ed.key_input.read(cx).value().trim().to_owned();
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
            ed.key_input.focus_handle(cx).focus(window, cx);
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
        let field = ed.key_input.clone();
        let task = self.runtime.spawn(byok_read_api_key(id));
        cx.notify();
        cx.spawn_in(window, async move |weak, cx| {
            let result = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update_in(cx, |this, window, cx| {
                let Some(ed) = this
                    .providers
                    .editor
                    .as_mut()
                    .filter(|ed| ed.key_input == field)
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

    fn start_provider_oauth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &self.providers.editor else {
            return;
        };
        if ed.busy {
            return;
        }
        let store = ProviderStore::new(&self.paths);
        let editing_id = ed.editing_id.clone();
        let logo_id = ed.logo_id.clone();
        let preset_name = ed.preset_name.clone();
        let provider_id = match ProviderPreset::resolve_id(&store, &logo_id, editing_id.clone()) {
            Ok(id) => id,
            Err(message) => {
                self.error(message, cx);
                return;
            }
        };

        if let Some(ed) = &mut self.providers.editor {
            ed.set_busy(true, cx);
            ed.oauth_signing_in = true;
            ed.models_fetch_failed = false;
            ed.usage_limit_reached = false;
        }
        cx.notify();

        enum SettingsOAuthOutcome {
            Success {
                provider_id: String,
                status: OAuthStatus,
                file: ProviderFile,
            },
            SignedInModelFetchFailed {
                provider_id: String,
                status: OAuthStatus,
                file: ProviderFile,
                err: String,
                usage_limit: bool,
            },
            Failed(String),
        }

        let previous = self
            .providers
            .editor
            .as_ref()
            .and_then(|ed| ed.saved_provider.clone());
        let id = provider_id.clone();
        let task = self.runtime.spawn(async move {
            if let Some(old) = previous.as_deref()
                && let Err(err) = store.check_current(old)
            {
                return SettingsOAuthOutcome::Failed(ui_fmt!(
                    "settings.providers.save_provider_editor.save_error",
                    err = err
                ));
            }
            let status = match start_chatgpt_oauth(&id).await {
                Ok(status) => status,
                Err(err) => return SettingsOAuthOutcome::Failed(err),
            };
            let mut file = previous.as_deref().cloned().unwrap_or_else(|| {
                ProviderFile::new(
                    id.clone(),
                    preset_name.clone(),
                    String::new(),
                    String::new(),
                )
            });
            file.name = if file.name.trim().is_empty() {
                preset_name
            } else {
                file.name
            };
            file.kind = "openai".into();
            file.base_url = OPENAI_OFFICIAL_BASE_URL.to_owned();
            if editing_id.is_none() {
                file.enabled = true;
                file.extra.insert("presetId".into(), Value::String(logo_id));
            }
            file.extra.insert("authMode".into(), json!("oauth"));
            file.extra.insert("customHeaders".into(), json!([]));
            file.extra.insert("queryParams".into(), json!([]));
            file.extra.remove("authHeaderName");
            file.extra.remove("authHeaderPrefix");

            if let Err(err) = store.save_edit(&file, previous.as_deref(), false, || Ok(())) {
                return SettingsOAuthOutcome::Failed(ui_fmt!(
                    "settings.providers.save_provider_editor.save_error",
                    err = err
                ));
            }

            let before_fetch = file.clone();
            let Some(input) = fetch_models_input(&file) else {
                return SettingsOAuthOutcome::SignedInModelFetchFailed {
                    provider_id: id,
                    status,
                    file,
                    err: ui_text!("settings.providers.refresh_provider.connection_auth_error")
                        .to_owned(),
                    usage_limit: false,
                };
            };

            match byok_fetch_models(input).await.and_then(require_models) {
                Ok(fetched) => {
                    let manual: Vec<Value> = file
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
                    file.models = merged;
                    file.extra.insert(
                        "lastFetchedAt".into(),
                        json!(
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_millis() as u64)
                                .unwrap_or(0)
                        ),
                    );
                    file.extra
                        .insert("lastConnectionStatus".into(), json!("verified"));
                    if let Err(err) = store.save_if_current(&file, &before_fetch) {
                        return SettingsOAuthOutcome::SignedInModelFetchFailed {
                            provider_id: id,
                            status,
                            file: before_fetch,
                            err: ui_fmt!(
                                "settings.providers.save_provider_editor.save_error",
                                err = err
                            ),
                            usage_limit: false,
                        };
                    }
                    SettingsOAuthOutcome::Success {
                        provider_id: id,
                        status,
                        file,
                    }
                }
                Err(err) => {
                    file.extra
                        .insert("lastConnectionStatus".into(), json!("failed"));
                    let err = match store.save_if_current(&file, &before_fetch) {
                        Ok(()) => err,
                        Err(error) => {
                            file = before_fetch;
                            ui_fmt!(
                                "settings.providers.save_provider_editor.save_error",
                                err = error
                            )
                        }
                    };
                    let usage_limit =
                        ByokErrorKind::classify(&err) == ByokErrorKind::ChatGptUsageLimitReached;
                    SettingsOAuthOutcome::SignedInModelFetchFailed {
                        provider_id: id,
                        status,
                        file,
                        err,
                        usage_limit,
                    }
                }
            }
        });

        let _ = window;
        cx.spawn(async move |weak, cx| {
            let outcome = task
                .await
                .unwrap_or_else(|e| SettingsOAuthOutcome::Failed(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                if let Some(ed) = &mut this.providers.editor {
                    ed.set_busy(false, cx);
                    ed.oauth_signing_in = false;
                }
                match outcome {
                    SettingsOAuthOutcome::Success {
                        provider_id,
                        status,
                        file,
                    } => {
                        this.providers
                            .oauth_connected
                            .insert(provider_id.clone(), status.connected);
                        this.providers
                            .oauth_reauth
                            .insert(provider_id.clone(), status.needs_reauth);
                        if let Some(ed) = &mut this.providers.editor {
                            ed.editing_id = Some(provider_id.clone());
                            ed.oauth_status = status;
                            ed.models_fetch_failed = false;
                            ed.usage_limit_reached = false;
                        }
                        this.sync_provider_editor(file);
                        let id_for_settings = provider_id.clone();
                        let mut welcome = false;
                        let saved = this.change(
                            SettingsChange::Providers,
                            |settings| {
                                welcome = mark_chatgpt_welcome(settings);
                                let mut ids = str_array(settings.extra.get("providerIds"));
                                if !ids.iter().any(|x| x == &id_for_settings) {
                                    ids.push(id_for_settings);
                                    settings.extra.insert("providerIds".into(), json!(ids));
                                }
                            },
                            cx,
                        );
                        this.providers.chatgpt_welcome = saved && welcome;
                        if saved && !welcome {
                            this.status(ui_text!("settings.providers.oauth.signed_in_done"), cx);
                        }
                        cx.emit(SettingsEvent::Changed(SettingsChange::Models));
                    }
                    SettingsOAuthOutcome::SignedInModelFetchFailed {
                        provider_id,
                        status,
                        file,
                        err,
                        usage_limit,
                    } => {
                        // Preserve succeeded OAuth login and saved provider ID so user can retry
                        // model fetch directly without signing in again or duplicating provider.
                        this.providers
                            .oauth_connected
                            .insert(provider_id.clone(), status.connected);
                        this.providers
                            .oauth_reauth
                            .insert(provider_id.clone(), status.needs_reauth);
                        if let Some(ed) = &mut this.providers.editor {
                            ed.editing_id = Some(provider_id.clone());
                            ed.oauth_status = status;
                            ed.models_fetch_failed = true;
                            ed.usage_limit_reached = usage_limit;
                        }
                        this.sync_provider_editor(file);
                        let id_for_settings = provider_id.clone();
                        let mut welcome = false;
                        let saved = this.change(
                            SettingsChange::Providers,
                            |settings| {
                                welcome = mark_chatgpt_welcome(settings);
                                let mut ids = str_array(settings.extra.get("providerIds"));
                                if !ids.iter().any(|x| x == &id_for_settings) {
                                    ids.push(id_for_settings);
                                    settings.extra.insert("providerIds".into(), json!(ids));
                                }
                            },
                            cx,
                        );
                        this.providers.chatgpt_welcome = saved && welcome;
                        if !saved {
                            return;
                        }
                        this.error(format_byok_error(&err), cx);
                    }
                    SettingsOAuthOutcome::Failed(err) => {
                        this.error(format_byok_error(&err), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sign_out_provider_oauth(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.providers.editor else {
            return;
        };
        if ed.busy {
            return;
        }
        let Some(provider_id) = ed.editing_id.clone() else {
            return;
        };
        ed.set_busy(true, cx);
        cx.notify();

        let id = provider_id.clone();
        let task = self
            .runtime
            .spawn(async move { sign_out_chatgpt_oauth(&id).await });
        cx.spawn(async move |weak, cx| {
            let res = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                if let Some(ed) = &mut this.providers.editor {
                    ed.set_busy(false, cx);
                    if res.is_ok() && ed.editing_id.as_deref() == Some(provider_id.as_str()) {
                        ed.oauth_status = OAuthStatus::default();
                        ed.models_fetch_failed = false;
                        ed.usage_limit_reached = false;
                    }
                }
                match res {
                    Ok(()) => {
                        this.providers
                            .oauth_connected
                            .insert(provider_id.clone(), false);
                        this.providers.oauth_reauth.insert(provider_id, false);
                        this.status(ui_text!("settings.providers.oauth.signed_out_done"), cx);
                        cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                    }
                    Err(err) => this.error(format_byok_error(&err), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn provider_oauth_field(
        &self,
        ed: &ProviderEditorState,
        busy: bool,
        p: &mumo_core::theme::ThemePalette,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let connected = ed.oauth_status.connected;
        let weak_err = cx.entity().downgrade();

        if !connected {
            return div().child(render_chatgpt_sign_in_button(
                "provider-oauth-signin",
                false,
                ed.oauth_signing_in,
                busy,
                p,
                cx.listener(|this, _, window, cx| {
                    this.start_provider_oauth(window, cx);
                }),
            ));
        }

        let status_text =
            if let Some(email) = ed.oauth_status.email.as_deref().filter(|e| !e.is_empty()) {
                ui_fmt!("settings.providers.oauth.connected_as", email = email)
            } else {
                ui_text!("settings.providers.oauth.connected").to_owned()
            };
        let retry_pid = ed.editing_id.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                group_surface(p).child(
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
                                .text_color(rgb(p.primary.rgb()))
                                .line_height(px(20.))
                                .child(icon(I::CheckCircle, 16.).flex_shrink_0().mt(px(2.)))
                                .child(div().min_w_0().child(SharedString::from(status_text))),
                        )
                        .when(ed.models_fetch_failed, |card| {
                            card.child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child(ui_text!("settings.providers.oauth.fetch_retry_hint")),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(px(8.))
                                .when_some(
                                    ed.models_fetch_failed.then_some(retry_pid).flatten(),
                                    |row, pid| {
                                        row.child(
                                            mumo_button(
                                                "provider-oauth-retry-models",
                                                ButtonVariant::Default,
                                                ButtonSize::Default,
                                                p,
                                            )
                                            .disabled(busy)
                                            .child(icon(I::ArrowsClockwise, 14.))
                                            .child(ui_text!(
                                                "settings.providers.preset_choices.retry_models"
                                            ))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.refresh_provider(&pid, cx);
                                                }),
                                            ),
                                        )
                                    },
                                )
                                .child(render_chatgpt_sign_in_button(
                                    "provider-oauth-signin",
                                    true,
                                    ed.oauth_signing_in,
                                    busy,
                                    p,
                                    cx.listener(|this, _, window, cx| {
                                        this.start_provider_oauth(window, cx);
                                    }),
                                ))
                                .child(
                                    mumo_button(
                                        "provider-oauth-signout",
                                        ButtonVariant::Ghost,
                                        ButtonSize::Default,
                                        p,
                                    )
                                    .disabled(busy)
                                    .child(ui_text!("settings.providers.oauth.sign_out"))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.sign_out_provider_oauth(cx);
                                        },
                                    )),
                                ),
                        ),
                ),
            )
            .child(render_chatgpt_usage_banner(
                "settings-oauth",
                ed.usage_limit_reached,
                p,
                move |msg, _, cx| {
                    let _ = weak_err.update(cx, |this, cx| this.error(msg, cx));
                },
            ))
    }

    fn provider_key_field(
        &self,
        ed: &ProviderEditorState,
        busy: bool,
        p: &mumo_core::theme::ThemePalette,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let show_input = !ed.key_saved || ed.key_editing;
        let field = if show_input {
            input_shell(
                p,
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(Input::new(&ed.key_input)))
                    .child(
                        mumo_icon_button(
                            "provider-key-reveal",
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
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(ed) = &mut this.providers.editor {
                                ed.reveal_key = !ed.reveal_key;
                                ed.key_input.update(cx, |input, cx| {
                                    input.set_masked(!ed.reveal_key, window, cx);
                                });
                                cx.notify();
                            }
                        })),
                    ),
            )
            .when(busy, |d| d.opacity(0.55))
        } else {
            input_shell(
                p,
                div()
                    .min_h(px(20.))
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child("••••••••••"),
            )
            .opacity(0.65)
        };
        let guide = show_input
            .then(|| api_key_guide(ed.kind, &ed.logo_id))
            .flatten();
        let weak_err = cx.entity().downgrade();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when_some(guide, |col, guide| {
                col.child(render_api_key_guide(
                    "settings-provider",
                    guide,
                    ed.key_guide_open,
                    busy,
                    p,
                    cx.listener(|this, _, _, cx| {
                        if let Some(ed) = &mut this.providers.editor {
                            ed.key_guide_open = !ed.key_guide_open;
                            cx.notify();
                        }
                    }),
                    move |msg, _, cx| {
                        let _ = weak_err.update(cx, |this, cx| this.error(msg, cx));
                    },
                ))
            })
            .child(field_label(
                if requires_api_key(ed.kind, ed.auth_mode) {
                    ui_text!("settings.providers.provider_editor_subpage.api_key")
                } else {
                    ui_text!("settings.providers.provider_editor_subpage.api_key_optional")
                },
                p,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(field))
                    .when(ed.key_editing, |row| {
                        row.child(
                            mumo_button(
                                "provider-cancel-key-edit",
                                ButtonVariant::Ghost,
                                ButtonSize::Default,
                                p,
                            )
                            .disabled(busy)
                            .child(ui_text!("common.cancel"))
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    if let Some(ed) = &mut this.providers.editor {
                                        ed.reset_key_input(window, cx);
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                    })
                    .when(!show_input, |row| {
                        row.child(
                            mumo_icon_button(
                                "provider-edit-key",
                                I::PencilSimple,
                                ui_text!("settings.providers.provider_editor_subpage.edit_key"),
                                ButtonSize::Icon,
                                p,
                            )
                            .disabled(busy)
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.edit_provider_key(window, cx);
                                },
                            )),
                        )
                        .child(
                            mumo_button(
                                "provider-del-key-btn",
                                ButtonVariant::Destructive,
                                ButtonSize::Icon,
                                p,
                            )
                            .accessibility_label(ui_text!(
                                "settings.providers.provider_editor_subpage.save_key_delete"
                            ))
                            .child(icon(I::Trash, 16.))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(ed) = &mut this.providers.editor {
                                    ed.confirm_delete_key = true;
                                    cx.notify();
                                }
                            })),
                        )
                    }),
            )
    }

    fn provider_extra_fields(
        ed: &ProviderEditorState,
        busy: bool,
        p: mumo_core::theme::ThemePalette,
        scheme: mumo_core::theme::ColorScheme,
        cx: &mut Context<Self>,
    ) -> (gpui_kit::Div, gpui_kit::Div) {
        let auth_label = ui_text!("settings.providers.open_provider_editor.auth");
        let mut auth_fields = div().flex().flex_col().gap(px(16.)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field_label(auth_label, &p))
                .child(
                    mumo_select(
                        "provider-auth-mode",
                        AUTH_OPTIONS
                            .iter()
                            .filter(|(mode, _, _)| *mode != AuthMode::OAuth)
                            .map(|(_, key, label)| SelectOption::new(*key, label()))
                            .collect(),
                        auth_mode_key(ed.auth_mode),
                        &p,
                        scheme,
                    )
                    .w_full(true)
                    .disabled(busy)
                    .accessibility_label(auth_label)
                    .on_change(cx.listener(|this, key, _, cx| {
                        if let Some((mode, _, _)) =
                            AUTH_OPTIONS.iter().find(|(_, value, _)| value == key)
                            && let Some(ed) = &mut this.providers.editor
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
            .gap(px(16.))
            .child(kv_editor_block(
                ui_text!("settings.providers.provider_editor_subpage.custom_header"),
                ui_text!("settings.providers.provider_editor_subpage.header_add"),
                false,
                busy,
                &ed.custom_headers,
                &p,
                cx,
            ))
            .child(kv_editor_block(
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

    pub(super) fn provider_editor_subpage(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let scheme = self.scheme;
        let Some(ed) = &self.providers.editor else {
            return div().into_any_element();
        };

        let editing_id = ed.editing_id.as_deref();
        let saved_provider = ed.saved_provider.as_deref();

        let busy = ed.busy || editing_id.is_some_and(|id| self.providers.testing.contains(id));

        let mut body: Vec<AnyElement> = Vec::new();

        if let Some(provider) = saved_provider
            && (ed.auth_mode != AuthMode::OAuth || ed.oauth_status.connected)
        {
            let pid = provider.id.clone();
            body.push(
                group_row(&p, false)
                    .px(px(0.))
                    .min_h(px(32.))
                    .py(px(0.))
                    .child(row_copy(
                        ui_text!("settings.providers.provider_editor_subpage.enabled"),
                        None,
                        &p,
                    ))
                    .child(
                        mumo_switch("provider-ed-enabled", provider.enabled, &p, scheme)
                            .disabled(busy)
                            .accessibility_label(ui_fmt!(
                                "settings.providers.provider_editor_subpage.accessible_name",
                                crate::turn_config::provider_display_name(provider)
                            ))
                            .on_toggle(cx.listener(move |this, &next, _, cx| {
                                this.toggle_provider_enabled(&pid, next, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }

        let is_chatgpt_oauth = ed.auth_mode == AuthMode::OAuth && !ed.is_gateway;

        if is_chatgpt_oauth {
            // ChatGPT OAuth: show ONLY the official-style login button / connected account status
            // and usage link (no connection name, Base URL, auth mode, or custom headers).
            body.push(
                self.provider_oauth_field(ed, busy, &p, cx)
                    .into_any_element(),
            );
            if let Some(provider) = saved_provider
                && ed.oauth_status.connected
            {
                body.push(self.provider_models_card(provider, ed, busy, &p, scheme, cx));
            }
        } else {
            let protocol_label = ui_text!("settings.providers.provider_editor_subpage.field_label");
            let identity_col = div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div()
                        .grid()
                        .grid_cols(if ed.is_gateway { 2 } else { 1 })
                        .gap(px(12.))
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
                        .when(ed.is_gateway, |row| {
                            row.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(field_label(protocol_label, &p))
                                    .child(
                                        mumo_select(
                                            "provider-gw-kind",
                                            GATEWAY_KINDS
                                                .iter()
                                                .map(|(kind, label)| {
                                                    SelectOption::new(kind_label(*kind), label())
                                                })
                                                .collect(),
                                            kind_label(ed.kind),
                                            &p,
                                            scheme,
                                        )
                                        .w_full(true)
                                        .disabled(busy)
                                        .accessibility_label(protocol_label)
                                        .on_change(
                                            cx.listener(|this, label, _, cx| {
                                                if let Some((kind, _)) = GATEWAY_KINDS
                                                    .iter()
                                                    .find(|(kind, _)| kind_label(*kind) == label)
                                                    && let Some(editor) = &mut this.providers.editor
                                                {
                                                    editor.kind = *kind;
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                    ),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(field_label(
                            if ed.is_gateway {
                                ui_text!("settings.providers.provider_editor_subpage.gateway_url")
                            } else {
                                ui_text!("settings.providers.provider_editor_subpage.url")
                            },
                            &p,
                        ))
                        .child(
                            input_shell(&p, Input::new(&ed.url_input))
                                .when(busy, |d| d.opacity(0.55)),
                        ),
                );

            let adv_open = ed.advanced_open;
            let mut auth_col = div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .pt(px(20.))
                .border_t_1()
                .border_color(surface_border(&p));

            let key_field = (ed.auth_mode != AuthMode::None || ed.key_saved)
                .then(|| self.provider_key_field(ed, busy, &p, cx));
            if ed.is_gateway {
                let (auth_fields, connection_fields) =
                    Self::provider_extra_fields(ed, busy, p, scheme, cx);
                auth_col = auth_col
                    .child(auth_fields)
                    .children(key_field)
                    .child(connection_fields);
            } else {
                let editor = cx.entity().downgrade();
                let advanced = crate::components::reveal::reveal_lazy(
                    "provider-adv-reveal",
                    adv_open,
                    move |_, cx| {
                        editor
                            .update(cx, |this, cx| {
                                let Some(ed) = &this.providers.editor else {
                                    return div().into_any_element();
                                };
                                let (auth_fields, connection_fields) =
                                    Self::provider_extra_fields(ed, busy, p, scheme, cx);
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(16.))
                                    .child(auth_fields)
                                    .child(connection_fields)
                                    .into_any_element()
                            })
                            .unwrap_or_else(|_| div().into_any_element())
                    },
                );
                auth_col = auth_col.children(key_field).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .items_start()
                        .child(
                            mumo_button(
                                "provider-adv-toggle",
                                ButtonVariant::Ghost,
                                ButtonSize::Default,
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
                                if let Some(editor) = &mut this.providers.editor {
                                    editor.advanced_open = !editor.advanced_open;
                                    cx.notify();
                                }
                            })),
                        )
                        .child(advanced),
                );
            }

            body.push(identity_col.into_any_element());
            body.push(auth_col.into_any_element());

            if let Some(provider) = saved_provider {
                body.push(self.provider_models_card(provider, ed, busy, &p, scheme, cx));
            }
        }

        let header_name = ed.name_input.read(cx).value();
        let header_name = header_name.trim();
        let header_name =
            if is_chatgpt_oauth && matches!(header_name, "ChatGPT" | "ChatGPT (OAuth)") {
                ui_text!("settings.providers.chatgpt_subscription")
            } else if header_name.is_empty() {
                &ed.preset_name
            } else {
                header_name
            };
        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .w_full()
            .child(back_button(
                "provider-ed-back",
                busy,
                &p,
                cx.listener(|this, _, _, cx| {
                    this.providers.editor = None;
                    cx.notify();
                }),
            ))
            .child(logo_tile(&ed.logo_id, ed.kind, &p))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(SharedString::from(header_name.to_owned())),
                    )
                    .when(header_name != kind_label(ed.kind), |header| {
                        header.child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(kind_label(ed.kind)),
                        )
                    }),
            )
            .into_any_element();

        let footer: Option<AnyElement> = if is_chatgpt_oauth {
            ed.editing_id.is_some().then(|| {
                div()
                    .flex()
                    .items_center()
                    .justify_start()
                    .w_full()
                    .child(
                        mumo_button(
                            "provider-ed-delete",
                            ButtonVariant::Destructive,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(busy)
                        .child(icon(I::Trash, 16.))
                        .child(ui_text!(
                            "settings.providers.provider_editor_subpage.delete_provider"
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(editor) = &mut this.providers.editor {
                                editor.confirm_delete_provider = true;
                                cx.notify();
                            }
                        })),
                    )
                    .into_any_element()
            })
        } else {
            Some(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .flex_wrap()
                    .w_full()
                    .gap(px(8.))
                    .when(ed.editing_id.is_some(), |row| {
                        row.child(
                            mumo_button(
                                "provider-ed-delete",
                                ButtonVariant::Destructive,
                                ButtonSize::Default,
                                &p,
                            )
                            .disabled(busy)
                            .child(icon(I::Trash, 16.))
                            .child(ui_text!(
                                "settings.providers.provider_editor_subpage.delete_provider"
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(editor) = &mut this.providers.editor {
                                    editor.confirm_delete_provider = true;
                                    cx.notify();
                                }
                            })),
                        )
                    })
                    .when(ed.editing_id.is_some(), |footer| {
                        footer.child(div().flex_1())
                    })
                    .child(
                        mumo_button(
                            "provider-ed-test",
                            ButtonVariant::Outline,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(busy)
                        .child(ui_text!(
                            "settings.providers.provider_editor_subpage.connection"
                        ))
                        .on_click(cx.listener(|this, _, _, cx| this.test_provider_editor(cx))),
                    )
                    .child(
                        mumo_button(
                            "provider-ed-save",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(busy)
                        .child(if busy {
                            ui_text!("settings.providers.provider_editor_subpage.label")
                        } else {
                            ui_text!("common.save")
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_provider_editor(window, cx);
                        })),
                    )
                    .into_any_element(),
            )
        };

        let subpage = settings_subpage("provider-editor-subpage", header, &ed.scroll, body, footer);
        let _ = window;
        subpage.into_any_element()
    }
}

impl ProviderEditorState {
    pub(super) fn set_busy(&mut self, busy: bool, cx: &mut Context<SettingsView>) {
        self.busy = busy;
        for input in [
            &self.name_input,
            &self.url_input,
            &self.key_input,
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
        self.reveal_key = false;
        self.key_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.set_masked(true, window, cx);
        });
    }
}

fn kv_editor_block(
    label: &'static str,
    add_label: &'static str,
    is_query: bool,
    busy: bool,
    rows: &[PairInputRow],
    p: &mumo_core::theme::ThemePalette,
    cx: &mut Context<SettingsView>,
) -> gpui_kit::Div {
    let mut col = div().flex().flex_col().gap(px(6.)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(field_label(label, p))
            .child(
                mumo_button(
                    SharedString::from(format!("kv-add-{label}")),
                    ButtonVariant::Ghost,
                    ButtonSize::Default,
                    p,
                )
                .disabled(busy)
                .accessibility_label(add_label)
                .child(icon(I::Plus, 15.))
                .child(add_label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(editor) = &mut this.providers.editor {
                        let row = PairInputRow {
                            name: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .placeholder(ui_text!("settings.providers.kv_editor_block.key"))
                            }),
                            value: cx.new(|cx| {
                                InputState::new(window, cx).placeholder(ui_text!(
                                    "settings.providers.open_provider_editor.placeholder_2"
                                ))
                            }),
                        };
                        if is_query {
                            editor.query_params.push(row);
                        } else {
                            editor.custom_headers.push(row);
                        }
                        cx.notify();
                    }
                })),
            ),
    );

    for (index, row) in rows.iter().enumerate() {
        col =
            col.child(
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
                            SharedString::from(format!("kv-del-{label}-{index}")),
                            ButtonVariant::Destructive,
                            ButtonSize::Icon,
                            p,
                        )
                        .accessibility_label(ui_text!("common.delete"))
                        .child(icon(I::Trash, 16.))
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(editor) = &mut this.providers.editor {
                                if is_query {
                                    if index < editor.query_params.len() {
                                        editor.query_params.remove(index);
                                    }
                                } else if index < editor.custom_headers.len() {
                                    editor.custom_headers.remove(index);
                                }
                                cx.notify();
                            }
                        })),
                    ),
            );
    }

    col
}
