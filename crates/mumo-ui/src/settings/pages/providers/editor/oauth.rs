use super::*;

impl SettingsView {
    pub(super) fn start_provider_oauth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn sign_out_provider_oauth(&mut self, cx: &mut Context<Self>) {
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
}
