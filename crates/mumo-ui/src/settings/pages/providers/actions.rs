use super::*;

impl SettingsView {
    pub(in crate::settings) fn refresh_provider(
        &mut self,
        provider_id: &str,
        cx: &mut Context<Self>,
    ) {
        let store = ProviderStore::new(&self.paths);
        if !self.providers.testing.insert(provider_id.to_owned()) {
            return;
        }
        if let Some(ed) = &mut self.providers.editor
            && ed.editing_id.as_deref() == Some(provider_id)
        {
            ed.set_busy(true, cx);
        }
        cx.notify();

        let id = provider_id.to_owned();
        let target = id.clone();
        let task = self.runtime.spawn(async move {
            let mut file = store.load(&target).map_err(|err| err.to_string())?;
            let result = refresh_models(&store, &mut file, SetupMode::Settings).await;
            Ok::<_, String>((file, result))
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update(cx, |this, cx| {
                this.providers.testing.remove(&id);
                if let Some(ed) = &mut this.providers.editor
                    && ed.editing_id.as_deref() == Some(id.as_str())
                {
                    ed.set_busy(false, cx);
                }
                let (file, result) = match result {
                    Ok(update) => update,
                    Err(err) => {
                        this.error(format_byok_error(&err), cx);
                        return;
                    }
                };
                let count = file.models.len();
                this.sync_provider_editor(file);
                let error_kind = result
                    .as_ref()
                    .err()
                    .map(|err| ByokErrorKind::classify(err));
                if let Some(ed) = &mut this.providers.editor
                    && ed.editing_id.as_deref() == Some(id.as_str())
                {
                    ed.models_fetch_failed = result.is_err();
                    ed.usage_limit_reached =
                        error_kind == Some(ByokErrorKind::ChatGptUsageLimitReached);
                    if error_kind == Some(ByokErrorKind::OAuthReauthRequired) {
                        ed.oauth_status.connected = false;
                        ed.oauth_status.needs_reauth = true;
                        this.providers.oauth_connected.insert(id.clone(), false);
                        this.providers.oauth_reauth.insert(id.clone(), true);
                    }
                }
                match result {
                    Ok(()) => {
                        this.status(
                            ui_fmt!(
                                "settings.providers.refresh.model_update_done",
                                count = count
                            ),
                            cx,
                        );
                        cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                    }
                    Err(err) => this.error(format_byok_error(&err), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::settings) fn delete_provider_key(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.providers.editor.as_mut().filter(|editor| !editor.busy) else {
            return;
        };
        let Some(id) = editor.editing_id.clone() else {
            return;
        };
        let field = editor.key_input.clone();
        editor.set_busy(true, cx);
        let delete_id = id.clone();
        let task = self
            .runtime
            .spawn_blocking(move || byok_store_api_key(&delete_id, None));
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update(cx, |this, cx| {
                if let Some(editor) = this
                    .providers
                    .editor
                    .as_mut()
                    .filter(|editor| editor.key_input == field)
                {
                    editor.set_busy(false, cx);
                    editor.confirm_delete_key = false;
                    if result.is_ok() {
                        editor.key_saved = false;
                        editor.key_editing = false;
                        editor.original_key = None;
                    }
                }
                if let Err(err) = result {
                    this.error(format_byok_error(&err), cx);
                } else {
                    this.providers.invalidate_catalog();
                    this.providers.has_key.insert(id.clone(), false);
                    this.invalidate_provider_speech(&id, cx);
                    cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                    this.status(
                        ui_text!("settings.providers.deletion.key_removed"),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn invalidate_provider_speech(&self, id: &str, cx: &mut Context<Self>) {
        if let Some(speech) = &self.speech {
            speech.update(cx, |ctrl, cx| {
                ctrl.gemini_providers
                    .retain(|conn| conn.gemini_provider_id.as_deref() != Some(id));
                cx.notify();
            });
        }
    }

    pub(in crate::settings) fn delete_provider(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.providers.editor.as_mut().filter(|ed| !ed.busy) else {
            return;
        };
        let Some(id) = editor.editing_id.clone() else {
            return;
        };
        let name = editor.name_input.read(cx).value().to_string();
        let field = editor.key_input.clone();
        editor.set_busy(true, cx);
        cx.notify();
        let store = ProviderStore::new(&self.paths);
        let settings = self.store.clone();
        let target = id.clone();
        let task = self.runtime.spawn_blocking(move || {
            store.delete_with_cleanup(&target, || {
                settings.patch_with_cleanup(
                    |settings| {
                        if let Some(ids) = settings
                            .extra
                            .get_mut("providerIds")
                            .and_then(Value::as_array_mut)
                        {
                            ids.retain(|entry| entry.as_str() != Some(&target));
                        }
                        if let Some(routes) = settings
                            .extra
                            .get_mut("ttsRoutes")
                            .and_then(Value::as_object_mut)
                        {
                            let connection = format!("byok-{target}");
                            routes.retain(|_, route| route["connectionId"] != connection);
                        }
                    },
                    || {
                        byok_store_api_key(&target, None).map_err(std::io::Error::other)?;
                        delete_oauth_credentials(&target).map_err(std::io::Error::other)?;
                        Ok(())
                    },
                )
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = task
                .await
                .unwrap_or_else(|err| Err(std::io::Error::other(err)));
            let _ = weak.update(cx, |this, cx| {
                let same_editor = this
                    .providers
                    .editor
                    .as_ref()
                    .is_some_and(|ed| ed.key_input == field);
                this.invalidate_provider_speech(&id, cx);
                cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                if let Err(err) = result {
                    if let Some(ed) = this.providers.editor.as_mut().filter(|_| same_editor) {
                        ed.set_busy(false, cx);
                        ed.confirm_delete_provider = false;
                    }
                    this.providers.invalidate_catalog();
                    this.request_settings_catalog(cx);
                    this.error(
                        ui_fmt!("settings.providers.deletion.failed", err = err),
                        cx,
                    );
                    return;
                }
                this.providers.invalidate_catalog();
                this.providers.has_key.remove(&id);
                this.providers.oauth_connected.remove(&id);
                this.providers.oauth_reauth.remove(&id);
                if same_editor {
                    this.providers.editor = None;
                }
                this.status(
                    ui_fmt!(
                        "settings.providers.deletion.completed",
                        name = name
                    ),
                    cx,
                );
            });
        })
        .detach();
    }

    pub(super) fn sync_provider_editor(&mut self, file: ProviderFile) {
        self.providers.invalidate_catalog();
        if let Some(ed) = &mut self.providers.editor
            && ed.editing_id.as_deref() == Some(file.id.as_str())
        {
            ed.saved_provider = Some(Arc::new(file));
            ed.model_catalog.get_mut().take();
        }
    }

    pub(in crate::settings::pages) fn toggle_provider_enabled(
        &mut self,
        id: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let store = ProviderStore::new(&self.paths);
        let result = store.load(id).and_then(|mut file| {
            let previous = file.clone();
            file.enabled = enabled;
            store.save_if_current(&file, &previous)?;
            Ok(file)
        });
        match result {
            Ok(file) => {
                self.sync_provider_editor(file);
                cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                cx.notify();
            }
            Err(err) => self.error(
                ui_fmt!(
                    "settings.providers.validation.save_error",
                    err = err
                ),
                cx,
            ),
        }
    }

    pub(in crate::settings) fn dismiss_provider_confirmation(&mut self) -> bool {
        if std::mem::take(&mut self.providers.chatgpt_welcome) {
            return true;
        }
        let Some(editor) = self.providers.editor.as_mut().filter(|editor| {
            editor.confirm_delete_provider
                || editor.confirm_delete_key
                || editor.deleting_model.is_some()
        }) else {
            return false;
        };
        if !editor.busy {
            editor.confirm_delete_provider = false;
            editor.confirm_delete_key = false;
            editor.deleting_model = None;
        }
        true
    }
}
