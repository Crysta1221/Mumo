use crate::components::dialog::confirm_delete_dialog;

use super::*;

impl SpeechConnectionEditor {
    fn set_inputs_disabled(&self, disabled: bool, cx: &mut Context<SettingsView>) {
        self.name_input
            .update(cx, |input, cx| input.set_disabled(disabled, cx));
        self.url_input
            .update(cx, |input, cx| input.set_disabled(disabled, cx));
        self.model_input
            .update(cx, |input, cx| input.set_disabled(disabled, cx));
        self.key_input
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
        let key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(ui_text!("settings.speech.open_speech_editor.api_key"))
                .masked(true)
        });
        name_input.focus_handle(cx).focus(window, cx);

        let meta = self
            .speech
            .as_ref()
            .and_then(|s| s.read(cx).engine_meta(&conn.kind).cloned());
        let needs_exec = meta.as_ref().is_some_and(|m| m.executable);
        let has_auth = meta.as_ref().is_some_and(|m| m.api_key_required.is_some());
        let kind_str = conn.kind.clone();
        let conn_id = conn.id.clone();
        let executable = conn.executable.clone().unwrap_or_default();

        self.speech_state.as_mut().expect("speech state").editor = Some(SpeechConnectionEditor {
            initial: conn,
            existing,
            name_input,
            url_input,
            model_input,
            key_input,
            executable,
            detected_path: None,
            detect_done: !needs_exec,
            key_saved: false,
            forget_key: false,
            confirm_delete: false,
            saving: false,
            scroll: ScrollHandle::new(),
        });

        if needs_exec
            && let Ok(parsed_kind) = serde_json::from_value::<tts::Engine>(Value::String(kind_str))
        {
            let task = self
                .runtime
                .spawn(async move { tts_detect_executable(parsed_kind).await });
            cx.spawn(async move |weak, cx| {
                let detected = task
                    .await
                    .ok()
                    .and_then(|res| res.ok())
                    .flatten()
                    .map(|p| p.to_string_lossy().into_owned());
                let _ = weak.update(cx, |this, cx| {
                    if let Some(st) = &mut this.speech_state
                        && let Some(editor) = &mut st.editor
                    {
                        editor.detected_path = detected;
                        editor.detect_done = true;
                        cx.notify();
                    }
                });
            })
            .detach();
        }

        if existing && has_auth {
            let task = self.runtime.spawn_blocking(move || tts_has_key(conn_id));
            cx.spawn(async move |weak, cx| {
                let saved = task.await.ok().and_then(|res| res.ok()).unwrap_or(false);
                let _ = weak.update(cx, |this, cx| {
                    if let Some(st) = &mut this.speech_state
                        && let Some(editor) = &mut st.editor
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

    pub(in crate::settings) fn pick_speech_executable(&mut self, cx: &mut Context<Self>) {
        let Some(st) = &self.speech_state else {
            return;
        };
        let Some(editor) = &st.editor else {
            return;
        };
        if editor.saving {
            return;
        }
        let kind_str = editor.initial.kind.clone();
        let Ok(kind) = serde_json::from_value::<tts::Engine>(Value::String(kind_str)) else {
            return;
        };
        if let Some(st) = &mut self.speech_state
            && let Some(ed) = &mut st.editor
        {
            ed.saving = true;
            ed.set_inputs_disabled(true, cx);
        }
        cx.notify();
        let task = self.runtime.spawn_blocking(move || {
            let file = rfd::FileDialog::new()
                .add_filter(
                    ui_text!("settings.speech.pick_speech_executable.file"),
                    &["exe"],
                )
                .pick_file()?;
            Some(tts_validate_executable(kind, file).map(|p| p.to_string_lossy().into_owned()))
        });
        cx.spawn(async move |weak, cx| {
            let outcome = task.await.ok().flatten();
            let _ = weak.update(cx, |this, cx| {
                if let Some(st) = &mut this.speech_state
                    && let Some(editor) = &mut st.editor
                {
                    editor.saving = false;
                    editor.set_inputs_disabled(false, cx);
                    if let Some(outcome) = outcome {
                        match outcome {
                            Ok(path) => {
                                let same_as_detected =
                                    editor.detected_path.as_deref().is_some_and(|d| d == path);
                                editor.executable = if same_as_detected {
                                    String::new()
                                } else {
                                    path
                                };
                            }
                            Err(err) => this.error(err, cx),
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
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
            executable,
            detected,
        ) = {
            let Some(st) = &self.speech_state else { return };
            let Some(ed) = &st.editor else { return };
            if ed.saving {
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
                ed.key_input.read(cx).value().trim().to_owned(),
                ed.key_saved,
                ed.forget_key,
                ed.executable.trim().to_owned(),
                ed.detected_path.clone(),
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
                "tcp" => ui_text!("settings.speech.save_speech_editor.input_required"),
                "local-http" => ui_text!("settings.speech.save_speech_editor.http_input_required"),
                _ => ui_text!("settings.speech.save_speech_editor.http_url_input_required"),
            };
            set_err(self, msg, Some(url_input), window, cx);
            return;
        }
        if meta.api_key_required.is_some() && clean_model.is_empty() {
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
                Some(key_input),
                window,
                cx,
            );
            return;
        }
        if meta.executable && executable.is_empty() && detected.is_none() {
            set_err(
                self,
                ui_text!("settings.speech.save_speech_editor.file_select_required"),
                None,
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
            url: meta.address.as_ref().map(|_| clean_url),
            model: has_auth.then_some(clean_model),
            executable: (meta.executable && !executable.is_empty()).then_some(executable),
        };

        if let Some(st) = &mut self.speech_state
            && let Some(ed) = &mut st.editor
        {
            ed.saving = true;
            ed.set_inputs_disabled(true, cx);
        }
        cx.notify();

        let conn_id = saved.id.clone();
        let should_write_key = has_auth && (!clean_key.is_empty() || forget_key || address_changed);
        let key_opt = (!clean_key.is_empty()).then_some(clean_key);
        let task = self.runtime.spawn_blocking(move || {
            if should_write_key {
                tts_store_key(conn_id, key_opt)?;
            }
            Ok::<_, String>(())
        });

        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| match result {
                Ok(()) => {
                    let saved_json = saved.to_json();
                    let id = saved.id.clone();
                    if let Some(ctrl) = &this.speech {
                        ctrl.update(cx, |c, _| c.invalidate_voices(&id));
                    }
                    let wrote = this.change(
                        SettingsChange::Speech,
                        |settings| {
                            let mut conns = load_connections(settings);
                            if let Some(slot) = conns.iter_mut().find(|c| c.id == id) {
                                *slot = saved.clone();
                            } else {
                                conns.push(saved.clone());
                            }
                            settings.extra.insert(
                                "ttsConnections".into(),
                                Value::Array(conns.into_iter().map(|c| c.to_json()).collect()),
                            );
                            let _ = saved_json;
                        },
                        cx,
                    );
                    if wrote {
                        if let Some(st) = &mut this.speech_state {
                            st.editor = None;
                        }
                        this.status(
                            ui_text!("settings.speech.save_speech_editor.speech_connection_save_done"),
                            cx,
                        );
                    } else if let Some(st) = &mut this.speech_state
                        && let Some(ed) = &mut st.editor
                    {
                        ed.saving = false;
                        ed.set_inputs_disabled(false, cx);
                    }
                    cx.notify();
                }
                Err(err) => {
                    if let Some(st) = &mut this.speech_state
                        && let Some(ed) = &mut st.editor
                    {
                        ed.saving = false;
                        ed.set_inputs_disabled(false, cx);
                    }
                    this.error(err, cx);
                }
            });
        })
        .detach();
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

        if let Some(st) = &mut self.speech_state
            && let Some(ed) = &mut st.editor
        {
            ed.saving = true;
            ed.set_inputs_disabled(true, cx);
        }
        let id_clone = id.clone();
        let task = self.runtime.spawn_blocking(move || {
            if has_auth {
                tts_store_key(id_clone, None)?;
            }
            Ok::<_, String>(())
        });
        cx.spawn(async move |weak, cx| {
            let res = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| match res {
                Ok(()) => {
                    if let Some(ctrl) = &this.speech {
                        ctrl.update(cx, |c, _| c.invalidate_voices(&id));
                    }
                    let wrote = this.change(
                        SettingsChange::Speech,
                        |settings| {
                            let conns: Vec<Value> = load_connections(settings)
                                .into_iter()
                                .filter(|c| c.id != id)
                                .map(|c| c.to_json())
                                .collect();
                            settings
                                .extra
                                .insert("ttsConnections".into(), Value::Array(conns));
                            let mut routes = load_routes(settings);
                            routes.retain(|_, r| r.connection_id != id);
                            let routes_obj: serde_json::Map<String, Value> =
                                routes.into_iter().map(|(k, v)| (k, v.to_json())).collect();
                            settings
                                .extra
                                .insert("ttsRoutes".into(), Value::Object(routes_obj));
                        },
                        cx,
                    );
                    if wrote {
                        if let Some(st) = &mut this.speech_state {
                            st.editor = None;
                        }
                        this.status(
                            ui_fmt!("settings.speech.delete_speech_editor.delete_done",
                                name = name
                            ),
                            cx,
                        );
                    } else if let Some(st) = &mut this.speech_state
                        && let Some(ed) = &mut st.editor
                    {
                        ed.saving = false;
                        ed.confirm_delete = false;
                        ed.set_inputs_disabled(false, cx);
                    }
                    cx.notify();
                }
                Err(err) => {
                    if let Some(st) = &mut this.speech_state
                        && let Some(ed) = &mut st.editor
                    {
                        ed.saving = false;
                        ed.confirm_delete = false;
                        ed.set_inputs_disabled(false, cx);
                    }
                    this.error(err, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn speech_editor_subpage(
        &self,
        speech_ctrl: &Entity<SpeechController>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let Some(st) = &self.speech_state else {
            return div().into_any_element();
        };
        let Some(ed) = &st.editor else {
            return div().into_any_element();
        };
        let meta = speech_ctrl.read(cx).engine_meta(&ed.initial.kind);
        let hint = meta.and_then(|m| m.hint.as_deref());
        let address_kind = meta.and_then(|m| m.address.as_deref());
        let uses_exec = meta.is_some_and(|m| m.executable);
        let has_auth = meta.is_some_and(|m| m.api_key_required.is_some());
        let path_missing = uses_exec && ed.executable.is_empty() && ed.detected_path.is_none();
        let busy = ed.saving || (uses_exec && !ed.detect_done);

        let mut body: Vec<AnyElement> = vec![
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field_label(
                    ui_text!("settings.speech.open_speech_editor.connection"),
                    &p,
                ))
                .child(input_shell(&p, Input::new(&ed.name_input)))
                .into_any_element(),
        ];

        if let Some(hint) = hint {
            body.push(
                div()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(SharedString::from(hint.to_owned()))
                    .into_any_element(),
            );
        }

        if let Some(addr) = address_kind {
            body.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(field_label(
                        if addr == "tcp" {
                            ui_text!("settings.speech.speech_editor_subpage.label")
                        } else {
                            ui_text!("settings.speech.speech_editor_subpage.url")
                        },
                        &p,
                    ))
                    .child(input_shell(&p, Input::new(&ed.url_input)))
                    .into_any_element(),
            );
        }

        if uses_exec {
            let shown_path = if !ed.executable.is_empty() {
                ed.executable.clone()
            } else {
                ed.detected_path.clone().unwrap_or_default()
            };
            let exec_status = if !ed.detect_done {
                ui_text!("settings.speech.speech_editor_subpage.label_2")
            } else if shown_path.is_empty() {
                ui_text!("settings.speech.speech_editor_subpage.file_select_error")
            } else if ed.executable.is_empty() {
                ui_text!("settings.speech.speech_editor_subpage.label_3")
            } else {
                ui_text!("settings.speech.speech_editor_subpage.select_file")
            };
            body.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(field_label(
                        ui_text!("settings.speech.speech_editor_subpage.file"),
                        &p,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(rgb(p.input.rgb()))
                                    .bg(rgb(p.muted.rgb()))
                                    .px(px(12.))
                                    .py(px(8.))
                                    .text_size(px(13.))
                                    .truncate()
                                    .child(SharedString::from(if shown_path.is_empty() {
                                        ui_text!("settings.speech.speech_editor_subpage.settings")
                                            .to_owned()
                                    } else {
                                        shown_path
                                    })),
                            )
                            .child(with_tooltip(
                                mumo_button(
                                    "speech-pick-exe",
                                    ButtonVariant::Outline,
                                    ButtonSize::Icon,
                                    &p,
                                )
                                .disabled(busy)
                                .child(icon(I::FolderOpen, 17.))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.pick_speech_executable(cx);
                                    },
                                )),
                                "speech-pick-exe-tip",
                                ui_text!("settings.speech.speech_editor_subpage.file_select"),
                                &p,
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(exec_status),
                    )
                    .into_any_element(),
            );
        }

        if has_auth {
            body.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label(ui_text!("settings.speech.open_speech_editor.model"), &p))
                            .child(input_shell(&p, Input::new(&ed.model_input))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(field_label(ui_text!("settings.speech.open_speech_editor.api_key"), &p))
                                    .when(ed.key_saved && !ed.forget_key, |row| {
                                        row.child(
                                            mumo_button(
                                                "speech-forget-key",
                                                ButtonVariant::Ghost,
                                                ButtonSize::Xs,
                                                &p,
                                            )
                                            .disabled(busy)
                                            .child(ui_text!("settings.speech.speech_editor_subpage.save_key_delete"))
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    if let Some(st) = &mut this.speech_state
                                                        && let Some(editor) = &mut st.editor
                                                    {
                                                        editor.forget_key = true;
                                                        cx.notify();
                                                    }
                                                }),
                                            ),
                                        )
                                    }),
                            )
                            .child(input_shell(&p, Input::new(&ed.key_input)))
                            .when(ed.key_saved && !ed.forget_key, |col| {
                                col.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.muted_foreground.rgb()))
                                        .child(ui_text!("settings.speech.speech_editor_subpage.key_input_required")),
                                )
                            }),
                    )
                    .into_any_element(),
            );
        }

        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(back_button(
                "speech-ed-back",
                busy,
                &p,
                cx.listener(|this, _, _, cx| {
                    if let Some(st) = &mut this.speech_state {
                        st.editor = None;
                        cx.notify();
                    }
                }),
            ))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(SharedString::from(ed.initial.name.clone())),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(8.))
            .when(ed.existing, |row| {
                row.child(
                    mumo_button(
                        "speech-ed-delete",
                        ButtonVariant::Destructive,
                        ButtonSize::Default,
                        &p,
                    )
                    .disabled(busy)
                    .child(ui_text!("common.delete"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(st) = &mut this.speech_state
                            && let Some(editor) = &mut st.editor
                        {
                            editor.confirm_delete = true;
                            cx.notify();
                        }
                    })),
                )
            })
            .child(div().flex_1())
            .child(
                mumo_button(
                    "speech-ed-cancel",
                    ButtonVariant::Ghost,
                    ButtonSize::Default,
                    &p,
                )
                .disabled(busy)
                .child(ui_text!("common.cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(st) = &mut this.speech_state {
                        st.editor = None;
                        cx.notify();
                    }
                })),
            )
            .child(
                mumo_button(
                    "speech-ed-save",
                    ButtonVariant::Default,
                    ButtonSize::Default,
                    &p,
                )
                .disabled(busy || path_missing)
                .child(if ed.saving {
                    ui_text!("settings.speech.speech_editor_subpage.label_4")
                } else {
                    ui_text!("common.save")
                })
                .on_click(cx.listener(|this, _, window, cx| this.save_speech_editor(window, cx))),
            )
            .into_any_element();

        let subpage = settings_subpage(
            "speech-conn-subpage",
            header,
            &ed.scroll,
            body,
            Some(footer),
        );

        subpage.into_any_element()
    }

    pub(in crate::settings) fn speech_confirmation(
        &self,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self.speech_state.as_ref()?.editor.as_ref()?;
        if !editor.confirm_delete {
            return None;
        }
        let confirm_name = &editor.initial.name;
        let busy = editor.saving;
        let p = self.palette;
        let scheme = self.scheme;
        Some(confirm_delete_dialog(
            "speech-conn-delete-confirm",
            true,
            ui_text!("settings.speech.speech_confirmation.connection_delete"),
            ui_fmt!("settings.speech.speech_confirmation.delete_language_voice",
                confirm_name = confirm_name
            ),
            ui_text!("common.delete"),
            busy,
            &p,
            scheme,
            cx.listener(|this, _, _, cx| {
                if let Some(st) = &mut this.speech_state
                    && let Some(editor) = &mut st.editor
                {
                    editor.confirm_delete = false;
                    cx.notify();
                }
            }),
            cx.listener(|this, _, _, cx| this.delete_speech_editor(cx)),
        ))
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
