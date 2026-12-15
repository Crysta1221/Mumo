use super::*;

impl SettingsView {
    pub(super) fn start_provider_oauth(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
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
        let provider_id = match ProviderPreset::resolve_id(&store, &logo_id, editing_id) {
            Ok(id) => id,
            Err(message) => {
                self.error(message, cx);
                return;
            }
        };

        let previous = ed.saved_provider.clone();
        let field = ed.key_input.clone();
        if let Some(ed) = &mut self.providers.editor {
            ed.set_busy(true, cx);
            ed.oauth_signing_in = true;
            ed.models_fetch_failed = false;
            ed.usage_limit_reached = false;
        }
        cx.notify();
        let task = self.runtime.spawn(async move {
            sign_in(
                &store,
                &provider_id,
                &logo_id,
                &preset_name,
                previous.as_deref(),
                SetupMode::Settings,
            )
            .await
        });

        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update(cx, |this, cx| {
                let editor = this
                    .providers
                    .editor
                    .as_mut()
                    .filter(|ed| ed.key_input == field);
                let same_editor = editor.is_some();
                if let Some(ed) = editor {
                    ed.set_busy(false, cx);
                    ed.oauth_signing_in = false;
                }
                let login = match result {
                    Ok(login) => login,
                    Err(err) => {
                        this.error(format_byok_error(&err), cx);
                        return;
                    }
                };
                let id = login.file.id.clone();
                this.providers
                    .oauth_connected
                    .insert(id.clone(), login.status.connected);
                this.providers
                    .oauth_reauth
                    .insert(id.clone(), login.status.needs_reauth);
                if same_editor && let Some(ed) = &mut this.providers.editor {
                    ed.editing_id = Some(id.clone());
                    ed.oauth_status = login.status;
                    ed.models_fetch_failed = login.fetch_error.is_some();
                    ed.usage_limit_reached = login.fetch_error.as_deref().is_some_and(|err| {
                        ByokErrorKind::classify(err) == ByokErrorKind::ChatGptUsageLimitReached
                    });
                }
                this.sync_provider_editor(login.file);
                let mut welcome = false;
                let saved = this.change(
                    SettingsChange::Providers,
                    |settings| {
                        register_provider_id(settings, &id);
                        welcome = mark_chatgpt_welcome(settings);
                    },
                    cx,
                );
                this.providers.chatgpt_welcome = saved && welcome;
                if let Some(err) = login.fetch_error {
                    if saved {
                        this.error(format_byok_error(&err), cx);
                    }
                } else {
                    if saved && !welcome {
                        this.status(ui_text!("settings.providers.oauth.signed_in_done"), cx);
                    }
                    cx.emit(SettingsEvent::Changed(SettingsChange::Models));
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
                        this.providers.invalidate_catalog();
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
