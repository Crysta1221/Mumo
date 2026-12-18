mod view;

use crate::components::input::InputLabelExt as _;
use crate::settings::SettingsEvent;

use super::*;

#[derive(Debug, PartialEq, Eq)]
enum KeyChange {
    Keep,
    Replace,
    Reauthorize,
}

fn key_change(
    saved: bool,
    original: Option<&str>,
    typed: &str,
    address_changed: bool,
) -> KeyChange {
    let typed = typed.trim();
    if !typed.is_empty() && original.map(str::trim) != Some(typed) {
        KeyChange::Replace
    } else if saved && address_changed {
        // Do not carry a prefilled credential to a different endpoint.
        KeyChange::Reauthorize
    } else {
        KeyChange::Keep
    }
}

struct InvalidSpeechEdit {
    message: &'static str,
    field: Option<Entity<InputState>>,
}

struct SpeechEdit {
    connection: SavedTtsConnection,
    replacement: Option<String>,
}

impl SpeechConnectionEditor {
    fn prepare_edit(
        &self,
        meta: &EngineSettings,
        cx: &gpui_kit::App,
    ) -> Result<SpeechEdit, InvalidSpeechEdit> {
        let name = self.name_input.read(cx).value().trim().to_owned();
        let url = self.url_input.read(cx).value().trim().to_owned();
        let model = self.model_input.read(cx).value().trim().to_owned();
        let key = self.key_input.field().read(cx).value().trim().to_owned();
        if name.is_empty() {
            return Err(InvalidSpeechEdit {
                message: ui_text!("settings.speech.validation.connection_input_required"),
                field: Some(self.name_input.clone()),
            });
        }
        if let Some(address) = meta.address
            && !address.accepts(&url)
        {
            return Err(InvalidSpeechEdit {
                message: match address {
                    Address::LocalHttp => {
                        ui_text!("settings.speech.validation.http_input_required")
                    }
                    Address::Http => {
                        ui_text!("settings.speech.validation.http_url_input_required")
                    }
                },
                field: Some(self.url_input.clone()),
            });
        }
        if meta.model_choice == ModelChoice::Manual && model.is_empty() {
            return Err(InvalidSpeechEdit {
                message: ui_text!("settings.speech.validation.model_input_required"),
                field: Some(self.model_input.clone()),
            });
        }
        let address_changed = self.existing
            && meta.address.is_some()
            && self.initial.url.as_deref().unwrap_or_default() != url;
        let change = key_change(
            self.key_saved,
            self.original_key.as_deref(),
            &key,
            address_changed,
        );
        let key_editing = self.original_key.is_some();
        if change == KeyChange::Reauthorize {
            return Err(InvalidSpeechEdit {
                message: ui_text!("settings.speech.validation.changed_endpoint"),
                field: key_editing.then(|| self.key_input.field().clone()),
            });
        }
        if key.is_empty()
            && (key_editing || (meta.api_key.is_some_and(|rule| rule.required) && !self.key_saved))
        {
            return Err(InvalidSpeechEdit {
                message: if self.initial.kind == Engine::Gemini.id() {
                    ui_text!("settings.speech.validation.gemini_key")
                } else {
                    ui_text!("settings.speech.validation.api_key_input_required")
                },
                field: Some(self.key_input.field().clone()),
            });
        }
        let connection = SavedTtsConnection {
            preset_id: self.initial.preset_id.clone(),
            models: Vec::new(),
            gemini_provider_id: None,
            id: self.initial.id.clone(),
            name,
            kind: self.initial.kind.clone(),
            url: if meta.address.is_some() {
                Some(url)
            } else {
                self.initial.url.clone()
            },
            model: (meta.model_choice != ModelChoice::None && !model.is_empty()).then_some(model),
            executable: None,
        };
        let replacement = (meta.api_key.is_some() && change == KeyChange::Replace).then_some(key);
        Ok(SpeechEdit {
            connection,
            replacement,
        })
    }

    fn busy(&self) -> bool {
        self.saving
    }

    fn set_busy(&mut self, disabled: bool, cx: &mut Context<SettingsView>) {
        self.saving = disabled;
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
        preset_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(speech) = &self.speech else {
            return;
        };
        let preset = speech.read(cx).presets().find(|p| p.id() == preset_id);
        let Some(preset) = preset else {
            return;
        };
        let conn = SavedTtsConnection {
            preset_id: Some(preset.id().to_owned()),
            models: Vec::new(),
            gemini_provider_id: None,
            id: Uuid::new_v4().to_string(),
            name: preset.name.into(),
            kind: preset.kind.id().into(),
            url: preset.url.map(str::to_owned),
            model: preset.model.map(str::to_owned),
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
                .input_label(ui_text!("settings.speech.fields.connection"))
                .placeholder(ui_text!("settings.speech.fields.connection"))
                .default_value(conn.name.clone())
        });
        let url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .input_label(ui_text!("settings.speech.fields.base_url"))
                .placeholder(ui_text!("settings.speech.fields.url"))
                .default_value(conn.url.clone().unwrap_or_default())
        });
        let model_input = cx.new(|cx| {
            InputState::new(window, cx)
                .input_label(ui_text!("settings.speech.fields.model"))
                .placeholder(ui_text!("settings.speech.fields.model"))
                .default_value(conn.model.clone().unwrap_or_default())
        });
        let key_input = crate::components::SecretInput::new(
            ui_text!("settings.speech.fields.api_key"),
            window,
            cx,
        );
        name_input.focus_handle(cx).focus(window, cx);

        let meta = self
            .speech
            .as_ref()
            .and_then(|s| s.read(cx).engine_meta(&conn.kind).copied());
        let has_auth = meta.as_ref().is_some_and(|m| m.api_key.is_some());
        let conn_id = conn.id.clone();

        let mut editor = SpeechConnectionEditor {
            initial: conn,
            existing,
            name_input,
            url_input,
            model_input,
            key_input: key_input.clone(),
            key_saved: false,
            original_key: None,
            confirm_delete: None,
            saving: false,
            scroll: ScrollHandle::new(),
        };
        if existing && has_auth {
            editor.set_busy(true, cx);
        }
        self.speech_state.as_mut().expect("speech state").editor = Some(editor);

        if existing && has_auth {
            let task = self.runtime.spawn_blocking(move || tts_has_key(conn_id));
            cx.spawn(async move |weak, cx| {
                let saved = task.await.unwrap_or_else(|err| Err(err.to_string()));
                let _ = weak.update(cx, |this, cx| {
                    if let Some(st) = &mut this.speech_state
                        && let Some(editor) = &mut st.editor
                        && editor.key_input == key_input
                    {
                        editor.set_busy(false, cx);
                        match saved {
                            Ok(has_key) => editor.key_saved = has_key,
                            Err(error) => {
                                // Unknown key presence must not allow changing the destination.
                                st.editor = None;
                                this.error(speech_error_message(error), cx);
                            }
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn edit_speech_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self
            .speech_state
            .as_mut()
            .and_then(|st| st.editor.as_mut())
            .filter(|ed| ed.existing && ed.key_saved && ed.original_key.is_none() && !ed.busy())
        else {
            return;
        };
        let id = editor.initial.id.clone();
        let field = editor.key_input.clone();
        editor.set_busy(true, cx);
        cx.notify();
        let task = self
            .runtime
            .spawn_blocking(move || mumo_core::tts::tts_read_key(id));
        cx.spawn_in(window, async move |weak, cx| {
            let result = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update_in(cx, |this, window, cx| {
                if !this.opened || this.active != SettingsSection::Speech {
                    return;
                }
                // A reopened editor has a different field, even for the same connection.
                let Some(editor) = this
                    .speech_state
                    .as_mut()
                    .and_then(|state| state.editor.as_mut())
                    .filter(|editor| editor.key_input == field)
                else {
                    return;
                };
                editor.set_busy(false, cx);
                match result {
                    Ok(key) => {
                        field.field().update(cx, |input, cx| {
                            input.set_masked(true, window, cx);
                            input.set_value(key.as_deref().unwrap_or_default(), window, cx);
                        });
                        editor.key_saved = key.is_some();
                        editor.original_key = key;
                        field.field().focus_handle(cx).focus(window, cx);
                    }
                    Err(error) => this.error(speech_error_message(error), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::settings) fn save_speech_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ed) = self
            .speech_state
            .as_ref()
            .and_then(|st| st.editor.as_ref())
            .filter(|ed| !ed.busy())
        else {
            return;
        };
        let Some(meta) = self
            .speech
            .as_ref()
            .and_then(|s| s.read(cx).engine_meta(&ed.initial.kind))
        else {
            return;
        };
        let SpeechEdit {
            connection: saved,
            replacement,
        } = match ed.prepare_edit(meta, cx) {
            Ok(edit) => edit,
            Err(err) => {
                if let Some(field) = err.field {
                    self.field_error(field, ed.scroll.clone(), err.message, window, cx);
                } else {
                    self.error(err.message, cx);
                }
                return;
            }
        };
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
                if let Some(key) = replacement {
                    tts_store_key(id, Some(key))?;
                }
                Ok(())
            },
            ui_text!("settings.speech.validation.speech_connection_save_done").into(),
            cx,
        );
    }

    fn delete_speech_key(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self
            .speech_state
            .as_mut()
            .and_then(|st| st.editor.as_mut())
            .filter(|ed| {
                !ed.busy()
                    && ed.existing
                    && ed.key_saved
                    && ed.confirm_delete == Some(SpeechDeletion::Key)
            })
        else {
            return;
        };
        let field = editor.key_input.clone();
        let id = editor.initial.id.clone();
        editor.set_busy(true, cx);
        cx.notify();

        let key_id = id.clone();
        let task = self
            .runtime
            .spawn_blocking(move || tts_store_key(key_id, None));
        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update(cx, |this, cx| {
                if let Some(editor) = this
                    .speech_state
                    .as_mut()
                    .and_then(|st| st.editor.as_mut())
                    .filter(|ed| ed.key_input == field)
                {
                    editor.set_busy(false, cx);
                    editor.confirm_delete = None;
                    if result.is_ok() {
                        editor.key_saved = false;
                        editor.original_key = None;
                    }
                }
                if let Err(err) = result {
                    this.error(speech_error_message(err), cx);
                } else {
                    if let Some(ctrl) = &this.speech {
                        ctrl.update(cx, |c, _| c.invalidate_catalogs(&id));
                    }
                    cx.emit(SettingsEvent::Changed(SettingsChange::Speech));
                    this.status(ui_text!("settings.providers.deletion.key_removed"), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::settings) fn delete_speech_editor(&mut self, cx: &mut Context<Self>) {
        let Some((id, name, has_auth)) = self.speech_state.as_ref().and_then(|st| {
            let ed = st.editor.as_ref()?;
            if ed.confirm_delete != Some(SpeechDeletion::Connection) {
                return None;
            }
            let has_auth = self
                .speech
                .as_ref()
                .and_then(|s| s.read(cx).engine_meta(&ed.initial.kind))
                .is_some_and(|m| m.api_key.is_some());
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
                "settings.speech.connection_removal.delete_done",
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
        editor.set_busy(true, cx);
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
                        ed.confirm_delete = None;
                        ed.set_busy(false, cx);
                    }
                }
                if let Err(error) = result {
                    this.error(
                        ui_fmt!(
                            "settings.navigation.settings_save_error",
                            error = speech_error_message(error.to_string())
                        ),
                        cx,
                    );
                    return;
                }
                if let Some(ctrl) = &this.speech {
                    ctrl.update(cx, |c, _| c.invalidate_catalogs(&id));
                    this.refresh_speech_catalogs(Some(&id), cx);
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
            .filter(|editor| editor.confirm_delete.is_some())
        else {
            return false;
        };
        if !editor.saving {
            editor.confirm_delete = None;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_key_prefill_never_reuses_a_saved_key_at_a_changed_address() {
        assert_eq!(key_change(true, None, "", false), KeyChange::Keep);
        assert_eq!(
            key_change(true, Some("saved"), "saved", false),
            KeyChange::Keep
        );
        assert_eq!(key_change(true, None, "", true), KeyChange::Reauthorize);
        assert_eq!(
            key_change(true, Some("saved"), " saved ", true),
            KeyChange::Reauthorize
        );
        assert_eq!(
            key_change(true, Some("saved"), "replacement", true),
            KeyChange::Replace
        );
        assert_eq!(key_change(false, None, "new", false), KeyChange::Replace);
        assert_eq!(key_change(false, None, "", true), KeyChange::Keep);
    }
}
