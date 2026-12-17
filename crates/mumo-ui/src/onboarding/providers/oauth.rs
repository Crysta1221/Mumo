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
        ed.saved_provider_id = Some(provider_id.clone());
        ed.oauth_signing_in = true;
        ed.models_fetch_failed = false;
        ed.usage_limit_reached = false;
        ed.set_inputs_disabled(true, cx);
        cx.notify();

        let task = self
            .runtime
            .spawn(async move { start_chatgpt_oauth(&provider_id).await });
        cx.spawn_in(window, async move |weak, cx| {
            let outcome = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update_in(cx, |this, _, cx| {
                let Some(ed) = &mut this.editor else {
                    return;
                };
                ed.oauth_signing_in = false;
                ed.set_inputs_disabled(ed.is_busy(), cx);
                match outcome {
                    Ok(status) => {
                        let first_login = !ed.oauth_status.connected;
                        ed.oauth_status = status;
                        if first_login
                            && !this
                                .store
                                .snapshot()
                                .extra
                                .get("chatgptWelcomeShown")
                                .and_then(serde_json::Value::as_bool)
                                .unwrap_or(false)
                        {
                            this.chatgpt_welcome = true;
                        }
                    }
                    Err(err) => this.show_error(format_byok_error(&err), cx),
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
                        if this
                            .pending_provider
                            .as_ref()
                            .is_some_and(|p| p.file.id == provider_id)
                        {
                            this.pending_provider = None;
                        }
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
