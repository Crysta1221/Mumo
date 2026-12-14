mod view;

use crate::settings::SettingsEvent;

use super::*;

impl SpeechConnectionEditor {
    fn busy(&self) -> bool {
        self.saving
    }

    fn set_inputs_disabled(&self, disabled: bool, cx: &mut Context<SettingsView>) {
        self.name_input
            .update(cx, |input, cx| input.set_disabled(disabled, cx));
        self.url_input
            .update(cx, |input, cx| input.set_disabled(disabled, cx));
        self.model_input
            .update(cx, |input, cx| input.set_disabled(disabled, cx));
        self.key_input
            .field()
            .update(cx, |input, cx| input.set_disabled(disabled, cx));
    }
}

impl SettingsView {
    pub(in crate::settings) fn speech_pick_preset(
        &mut self,
        preset_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(speech) = &self.speech else {
            return;
        };
        let preset: Option<SpeechPreset> = speech
            .read(cx)
            .engines()
            .iter()
            .flat_map(|engine| engine.presets.iter())
            .find(|p| p.name == preset_name)
            .cloned();
        let Some(preset) = preset else {
            return;
        };
        let conn = SavedTtsConnection {
            preset_id: Some(preset.id().to_owned()),
            gemini_models: Vec::new(),
            gemini_provider_id: None,
            id: Uuid::new_v4().to_string(),
            name: preset.name,
            kind: preset.kind,
            url: preset.url,
            model: preset.model,
            executable: None,
        };
        self.open_speech_editor(conn, false, window, cx);
    }

    pub(in crate::settings) fn open_speech_editor(
        &mut self,
        conn: SavedTtsConnection,
        existing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(ui_text!("settings.speech.open_speech_editor.connection"))
                .default_value(conn.name.clone())
        });
        let url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(ui_text!("settings.speech.open_speech_editor.url"))
                .default_value(conn.url.clone().unwrap_or_default())
        });
        let model_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(ui_text!("settings.speech.open_speech_editor.model"))
                .default_value(conn.model.clone().unwrap_or_default())
        });
        let key_input = crate::components::SecretInput::new(
            ui_text!("settings.speech.open_speech_editor.api_key"),
            window,
            cx,
        );
        name_input.focus_handle(cx).focus(window, cx);

        let meta = self
            .speech
            .as_ref()
            .and_then(|s| s.read(cx).engine_meta(&conn.kind).cloned());
        let has_auth = meta.as_ref().is_some_and(|m| m.api_key_required.is_some());
        let conn_id = conn.id.clone();

        self.speech_state.as_mut().expect("speech state").editor = Some(SpeechConnectionEditor {
            initial: conn,
            existing,
            name_input,
            url_input,
            model_input,
            key_input: key_input.clone(),
            key_saved: false,
            forget_key: false,
            confirm_delete: false,
            saving: false,
            scroll: ScrollHandle::new(),
        });

        if existing && has_auth {
            let task = self.runtime.spawn_blocking(move || tts_has_key(conn_id));
            cx.spawn(async move |weak, cx| {
                let saved = task.await.ok().and_then(|res| res.ok()).unwrap_or(false);
                let _ = weak.update(cx, |this, cx| {
                    if let Some(st) = &mut this.speech_state
                        && let Some(editor) = &mut st.editor
                        && editor.key_input == key_input
                    {
                        editor.key_saved = saved;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    pub(in crate::settings) fn save_speech_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(meta) = self.speech_state.as_ref().and_then(|st| {
            let ed = st.editor.as_ref()?;
            self.speech
                .as_ref()
                .and_then(|s| s.read(cx).engine_meta(&ed.initial.kind).cloned())
        }) else {
            return;
        };

        let (
            initial,
            existing,
            name_input,
            url_input,
            model_input,
            key_input,
            clean_name,
            clean_url,
            clean_model,
            clean_key,
            key_saved,
            forget_key,
        ) = {
            let Some(st) = &self.speech_state else { return };
            let Some(ed) = &st.editor else { return };
            if ed.busy() {
                return;
            }
            (
                ed.initial.clone(),
                ed.existing,
                ed.name_input.clone(),
                ed.url_input.clone(),
                ed.model_input.clone(),
                ed.key_input.clone(),
                ed.name_input.read(cx).value().trim().to_owned(),
                ed.url_input.read(cx).value().trim().to_owned(),
                ed.model_input.read(cx).value().trim().to_owned(),
                ed.key_input.field().read(cx).value().trim().to_owned(),
                ed.key_saved,
                ed.forget_key,
            )
        };

        let set_err = |this: &mut Self,
                       msg: &str,
                       focus_field: Option<Entity<InputState>>,
                       window: &mut Window,
                       cx: &mut Context<Self>| {
            if let Some(field) = focus_field {
                field.focus_handle(cx).focus(window, cx);
            }
            this.error(msg, cx);
        };

        if clean_name.is_empty() {
            set_err(
                self,
                ui_text!("settings.speech.save_speech_editor.connection_input_required"),
                Some(name_input),
                window,
                cx,
            );
            return;
        }
        if let Some(address) = meta.address.as_deref()
            && !validate_url(&clean_url, address)
        {
            let msg = match address {
                "local-http" => ui_text!("settings.speech.save_speech_editor.http_input_required"),
                _ => ui_text!("settings.speech.save_speech_editor.http_url_input_required"),
            };
            set_err(self, msg, Some(url_input), window, cx);
            return;
        }
        if meta.model_choice == ModelChoice::Manual && clean_model.is_empty() {
            set_err(
                self,
                ui_text!("settings.speech.save_speech_editor.model_input_required"),
                Some(model_input),
                window,
                cx,
            );
            return;
        }
        if meta.api_key_required == Some(true) && clean_key.is_empty() && (!key_saved || forget_key)
        {
            set_err(
                self,
                meta.api_key_missing_message.as_deref().unwrap_or(ui_text!(
                    "settings.speech.save_speech_editor.api_key_input_required"
                )),
                Some(key_input.field().clone()),
                window,
                cx,
            );
            return;
        }
        let address_changed =
            existing && meta.address.is_some() && initial.url.as_deref().unwrap_or("") != clean_url;
        let has_auth = meta.api_key_required.is_some();
        let saved = SavedTtsConnection {
            preset_id: initial.preset_id.clone(),
            gemini_models: Vec::new(),
            gemini_provider_id: None,
            id: initial.id.clone(),
            name: clean_name,
            kind: initial.kind.clone(),
            url: if meta.address.is_some() {
                Some(clean_url)
            } else {
                initial.url.clone()
            },
            model: (meta.model_choice != ModelChoice::None && !clean_model.is_empty())
                .then_some(clean_model),
            executable: None,
        };

        let should_write_key = has_auth && (!clean_key.is_empty() || forget_key || address_changed);
        self.persist_speech_edit(
            move |settings| {
                let mut conns = load_connections(settings);
                if let Some(slot) = conns.iter_mut().find(|c| c.id == saved.id) {
                    *slot = saved;
                } else {
                    conns.push(saved);
                }
                settings.extra.insert(
                    "ttsConnections".into(),
                    Value::Array(conns.iter().map(SavedTtsConnection::to_json).collect()),
                );
            },
            move |id| {
                if should_write_key {
                    tts_store_key(id, (!clean_key.is_empty()).then_some(clean_key))?;
                }
                Ok(())
            },
            ui_text!("settings.speech.save_speech_editor.speech_connection_save_done").into(),
            cx,
        );
    }

    pub(in crate::settings) fn delete_speech_editor(&mut self, cx: &mut Context<Self>) {
        let Some((id, name, has_auth)) = self.speech_state.as_ref().and_then(|st| {
            let ed = st.editor.as_ref()?;
            let has_auth = self
                .speech
                .as_ref()
                .and_then(|s| s.read(cx).engine_meta(&ed.initial.kind))
                .is_some_and(|m| m.api_key_required.is_some());
            Some((ed.initial.id.clone(), ed.initial.name.clone(), has_auth))
        }) else {
            return;
        };

        self.persist_speech_edit(
            move |settings| {
                let conns = load_connections(settings)
                    .into_iter()
                    .filter(|c| c.id != id)
                    .map(|c| c.to_json())
                    .collect();
                settings
                    .extra
                    .insert("ttsConnections".into(), Value::Array(conns));
                let mut routes = load_routes(settings);
                routes.retain(|_, r| r.connection_id != id);
                let routes_obj = routes.into_iter().map(|(k, v)| (k, v.to_json())).collect();
                settings
                    .extra
                    .insert("ttsRoutes".into(), Value::Object(routes_obj));
            },
            move |id| {
                if has_auth {
                    tts_store_key(id, None)?;
                }
                Ok(())
            },
            ui_fmt!(
                "settings.speech.delete_speech_editor.delete_done",
                name = name
            ),
            cx,
        );
    }

    fn persist_speech_edit(
        &mut self,
        edit: impl FnOnce(&mut SettingsFile) + Send + 'static,
        update_key: impl FnOnce(String) -> Result<(), String> + Send + 'static,
        success: String,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self
            .speech_state
            .as_mut()
            .and_then(|st| st.editor.as_mut())
            .filter(|ed| !ed.busy())
        else {
            return;
        };
        let field = editor.key_input.clone();
        let id = editor.initial.id.clone();
        editor.saving = true;
        editor.set_inputs_disabled(true, cx);
        cx.notify();

        let store = self.store.clone();
        let key_id = id.clone();
        let task = self.runtime.spawn_blocking(move || {
            store.patch_with_cleanup(edit, || update_key(key_id).map_err(std::io::Error::other))
        });
        cx.spawn(async move |weak, cx| {
            let result = task
                .await
                .unwrap_or_else(|err| Err(std::io::Error::other(err)));
            let _ = weak.update(cx, |this, cx| {
                if let Some(st) = &mut this.speech_state
                    && let Some(ed) = &mut st.editor
                    && ed.key_input == field
                {
                    if result.is_ok() {
                        st.editor = None;
                    } else {
                        ed.saving = false;
                        ed.confirm_delete = false;
                        ed.set_inputs_disabled(false, cx);
                    }
                }
                if let Err(error) = result {
                    this.error(
                        ui_fmt!(
                            "settings.navigation.change.settings_save_error",
                            error = error
                        ),
                        cx,
                    );
                    return;
                }
                if let Some(ctrl) = &this.speech {
                    ctrl.update(cx, |c, _| c.invalidate_voices(&id));
                }
                cx.emit(SettingsEvent::Changed(SettingsChange::Speech));
                this.status(success, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::settings) fn dismiss_speech_confirmation(&mut self) -> bool {
        let Some(editor) = self
            .speech_state
            .as_mut()
            .and_then(|state| state.editor.as_mut())
            .filter(|editor| editor.confirm_delete)
        else {
            return false;
        };
        if !editor.saving {
            editor.confirm_delete = false;
        }
        true
    }
}
