use super::*;

impl OnboardingView {
    pub(super) fn build_oauth_provider_file(
        mut file: ProviderFile,
        preset_id: &str,
        preset_name: &str,
    ) -> ProviderFile {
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

    pub(super) fn start_onboarding_oauth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let existing = ed.saved_provider_id.is_some();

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
            let store = ProviderStore::new(&paths);
            let previous = match existing.then(|| store.load(&id)).transpose() {
                Ok(value) => value,
                Err(err) => {
                    return OnboardingOAuthOutcome::Failed(ui_fmt!(
                        "onboarding.providers.save_failed",
                        err = err
                    ));
                }
            };
            let status = match start_chatgpt_oauth(&id).await {
                Ok(status) => status,
                Err(err) => return OnboardingOAuthOutcome::Failed(err),
            };
            let initial = previous.clone().unwrap_or_else(|| {
                ProviderFile::new(
                    id.clone(),
                    preset_name.clone(),
                    String::new(),
                    String::new(),
                )
            });
            let mut file = Self::build_oauth_provider_file(initial, &preset_id, &preset_name);
            let before_fetch = file.clone();
            if let Err(err) = store.save_edit(&file, previous.as_ref(), false, || Ok(())) {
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
                    if let Err(err) = store.save_if_current(&file, &before_fetch) {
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
                    let err = match store.save_if_current(&file, &before_fetch) {
                        Ok(()) => err,
                        Err(error) => ui_fmt!("onboarding.providers.save_failed", err = error),
                    };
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
                            this.chatgpt_connected = status.connected && !status.needs_reauth;
                            ed.oauth_status = status;
                            ed.models_fetch_failed = false;
                            ed.usage_limit_reached = false;
                        }
                        let mut welcome = false;
                        if !this.patch_settings(
                            SettingsChange::Providers,
                            |settings| {
                                register_provider_id(settings, &provider_id);
                                welcome = mark_chatgpt_welcome(settings);
                            },
                            cx,
                        ) {
                            return;
                        }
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
                            this.chatgpt_connected = status.connected && !status.needs_reauth;
                            ed.oauth_status = status;
                            ed.models_fetch_failed = true;
                            ed.usage_limit_reached = usage_limit;
                        }
                        let mut welcome = false;
                        if !this.patch_settings(
                            SettingsChange::Providers,
                            |settings| {
                                register_provider_id(settings, &provider_id);
                                welcome = mark_chatgpt_welcome(settings);
                            },
                            cx,
                        ) {
                            return;
                        }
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

    pub(in super::super) fn retry_onboarding_oauth_model_fetch(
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
            let before_fetch = file.clone();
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
            store
                .save_if_current(&file, &before_fetch)
                .map_err(|e| e.to_string())?;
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
                        cx.emit(crate::onboarding::OnboardingEvent::Changed(
                            SettingsChange::Providers,
                        ));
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

    pub(super) fn sign_out_onboarding_oauth(&mut self, cx: &mut Context<Self>) {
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
                        this.chatgpt_connected = false;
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
}
