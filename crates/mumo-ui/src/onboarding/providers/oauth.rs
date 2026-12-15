use super::*;

impl OnboardingView {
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

        let task = self.runtime.spawn(async move {
            let previous = existing
                .then(|| store.load(&provider_id))
                .transpose()
                .map_err(|err| ui_fmt!("onboarding.providers.save_failed", err = err))?;
            sign_in(
                &store,
                &provider_id,
                &preset_id,
                &preset_name,
                previous.as_ref(),
                SetupMode::Onboarding,
            )
            .await
        });

        cx.spawn_in(window, async move |weak, cx| {
            let outcome = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update_in(cx, |this, window, cx| {
                if let Some(ed) = &mut this.editor {
                    ed.oauth_signing_in = false;
                    ed.set_inputs_disabled(ed.is_busy(), cx);
                }
                let login = match outcome {
                    Ok(login) => login,
                    Err(err) => {
                        this.refresh_catalog(None, false, cx);
                        this.show_error(format_byok_error(&err), cx);
                        return;
                    }
                };
                let provider_id = login.file.id;
                if let Some(ed) = &mut this.editor {
                    ed.saved_provider_id = Some(provider_id.clone());
                    this.chatgpt_connected = login.status.connected && !login.status.needs_reauth;
                    ed.oauth_status = login.status;
                    ed.models_fetch_failed = login.fetch_error.is_some();
                    ed.usage_limit_reached = login.fetch_error.as_deref().is_some_and(|err| {
                        ByokErrorKind::classify(err) == ByokErrorKind::ChatGptUsageLimitReached
                    });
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
                    this.refresh_catalog(None, false, cx);
                    return;
                }
                this.chatgpt_welcome = welcome;
                if let Some(err) = login.fetch_error {
                    this.show_error(
                        ui_fmt!(
                            "onboarding.providers.fetch_failed",
                            err = format_byok_error(&err)
                        ),
                        cx,
                    );
                } else {
                    this.go_to_step(Step::Models, window, cx);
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
        ed.saving = true;
        if let Some(ed) = &self.editor {
            ed.set_inputs_disabled(true, cx);
        }
        cx.notify();

        let store = ProviderStore::new(&self.paths);
        let task = self.runtime.spawn(async move {
            let mut file = store.load(&provider_id).map_err(|err| err.to_string())?;
            refresh_models(&store, &mut file, SetupMode::Onboarding).await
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
                this.refresh_catalog(None, false, cx);
                match res {
                    Ok(()) => {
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
                        this.refresh_catalog(None, false, cx);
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
