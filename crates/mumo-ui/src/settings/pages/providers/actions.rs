use super::*;

impl SettingsView {
    pub(in crate::settings) fn refresh_key_presence(&mut self, cx: &mut Context<Self>) {
        let store = ProviderStore::new(&self.paths);
        let task = self.runtime.spawn(async move {
            let mut keys = HashMap::new();
            let mut oauth = HashMap::new();
            let mut reauth = HashMap::new();
            let mut failure = None;
            for id in store.list_ids().map_err(|err| err.to_string())? {
                let file = match store.load(&id) {
                    Ok(file) => file,
                    Err(err) => {
                        failure.get_or_insert_with(|| format!("{id}: {err}"));
                        continue;
                    }
                };
                if parse_auth_mode(file.extra.get("authMode")) == AuthMode::OAuth {
                    match get_oauth_status(&id) {
                        Ok(status) => {
                            oauth.insert(id.clone(), status.as_ref().is_some_and(|s| s.connected));
                            reauth.insert(id, status.as_ref().is_some_and(|s| s.needs_reauth));
                        }
                        Err(err) => {
                            failure.get_or_insert(err);
                        }
                    }
                } else {
                    match byok_has_api_key(id.clone()).await {
                        Ok(saved) => {
                            keys.insert(id, saved);
                        }
                        Err(err) => {
                            failure.get_or_insert(err);
                        }
                    }
                }
            }
            Ok::<_, String>((keys, oauth, reauth, failure))
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update(cx, |this, cx| {
                let failure = match result {
                    Ok((keys, oauth, reauth, failure)) => {
                        this.providers.has_key.extend(keys);
                        this.providers.oauth_connected.extend(oauth);
                        this.providers.oauth_reauth.extend(reauth);
                        failure
                    }
                    Err(err) => Some(err),
                };
                if let Some(err) = failure {
                    this.error(ui_fmt!("settings.providers.read_failed", err = err), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::settings) fn refresh_provider(
        &mut self,
        provider_id: &str,
        cx: &mut Context<Self>,
    ) {
        let store = ProviderStore::new(&self.paths);
        let file = match store.load(provider_id) {
            Ok(file) => file,
            Err(err) => {
                self.error(err.to_string(), cx);
                return;
            }
        };
        let Some(input) = fetch_models_input(&file) else {
            self.error(
                ui_text!("settings.providers.refresh_provider.connection_auth_error"),
                cx,
            );
            return;
        };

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
        let paths = Arc::new(self.paths.clone());
        let task = self
            .runtime
            .spawn(async move { byok_fetch_models(input).await });

        cx.spawn(async move |weak, cx| {
            let res = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                this.providers.testing.remove(&id);
                if let Some(ed) = &mut this.providers.editor
                    && ed.editing_id.as_deref() == Some(id.as_str())
                {
                    ed.set_busy(false, cx);
                }
                let store = ProviderStore::new(&paths);
                let mut current = file.clone();
                match merge_discovered_models(&file.models, res) {
                    Ok(models) => {
                        current.models = models;
                        current.extra.insert(
                            "lastFetchedAt".into(),
                            json!(
                                std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_millis() as u64)
                                    .unwrap_or(0)
                            ),
                        );
                        current
                            .extra
                            .insert("lastConnectionStatus".into(), json!("verified"));
                        let count = current.models.len();
                        if let Err(err) = store.save_if_current(&current, &file) {
                            this.error(
                                ui_fmt!(
                                    "settings.providers.save_provider_editor.save_error",
                                    err = err
                                ),
                                cx,
                            );
                            return;
                        }
                        this.sync_provider_editor(current);
                        if let Some(ed) = &mut this.providers.editor
                            && ed.editing_id.as_deref() == Some(id.as_str())
                        {
                            ed.models_fetch_failed = false;
                            ed.usage_limit_reached = false;
                        }
                        this.status(
                            ui_fmt!(
                                "settings.providers.refresh_provider.model_update_done",
                                count = count
                            ),
                            cx,
                        );
                        cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                    }
                    Err(err) => {
                        let kind = ByokErrorKind::classify(&err);
                        current
                            .extra
                            .insert("lastConnectionStatus".into(), json!("failed"));
                        if let Err(save_error) = store.save_if_current(&current, &file) {
                            this.error(
                                ui_fmt!(
                                    "settings.providers.save_provider_editor.save_error",
                                    err = save_error
                                ),
                                cx,
                            );
                            return;
                        }
                        this.sync_provider_editor(current);
                        if let Some(ed) = &mut this.providers.editor
                            && ed.editing_id.as_deref() == Some(id.as_str())
                        {
                            ed.models_fetch_failed = true;
                            ed.usage_limit_reached =
                                kind == ByokErrorKind::ChatGptUsageLimitReached;
                            if kind == ByokErrorKind::OAuthReauthRequired {
                                ed.oauth_status.connected = false;
                                ed.oauth_status.needs_reauth = true;
                                this.providers.oauth_connected.insert(id.clone(), false);
                                this.providers.oauth_reauth.insert(id.clone(), true);
                            }
                        }
                        this.error(format_byok_error(&err), cx);
                    }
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
                    this.providers.has_key.insert(id.clone(), false);
                    this.invalidate_provider_speech(&id, cx);
                    cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                    this.status(
                        ui_text!("settings.providers.delete_provider_key.api_key_delete_done"),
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
                    this.refresh_key_presence(cx);
                    this.error(
                        ui_fmt!("settings.providers.delete_provider.failed", err = err),
                        cx,
                    );
                    return;
                }
                this.providers.has_key.remove(&id);
                this.providers.oauth_connected.remove(&id);
                this.providers.oauth_reauth.remove(&id);
                if same_editor {
                    this.providers.editor = None;
                }
                this.status(
                    ui_fmt!(
                        "settings.providers.delete_provider.delete_done",
                        name = name
                    ),
                    cx,
                );
            });
        })
        .detach();
    }

    pub(super) fn sync_provider_editor(&mut self, file: ProviderFile) {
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
                    "settings.providers.save_provider_editor.save_error",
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
