use super::*;

fn preset_added(preset: &SpeechPreset, connections: &[SavedTtsConnection]) -> bool {
    connections.iter().any(|conn| {
        if conn.kind != preset.kind {
            return false;
        }
        if let Some(id) = &conn.preset_id {
            return id == preset.id();
        }
        // Older connections only stored the editable name and address.
        if conn.name == preset.name {
            return true;
        }
        let saved = conn
            .url
            .as_deref()
            .unwrap_or_default()
            .trim_end_matches('/');
        if preset.kind == "speech_api" {
            let irodori = conn.model.as_deref() == Some("irodori-tts")
                || saved == "http://127.0.0.1:8088/v1"
                || conn.name == "Irodori TTS";
            return irodori == (preset.model.as_deref() == Some("irodori-tts"));
        }
        preset
            .url
            .as_ref()
            .is_none_or(|url| saved == url.trim_end_matches('/'))
    })
}

fn engine_items(connections: &[SavedTtsConnection], code: &str) -> Vec<PopoverItem> {
    let mut items = vec![PopoverItem::new(
        "__os__",
        ui_text!("settings.speech.speech_page.voice"),
    )];
    for conn in connections.iter().filter(|c| c.supports_language(code)) {
        if conn.gemini_models.is_empty() {
            items.push(PopoverItem::new(&conn.id, &conn.name));
        } else {
            for (id, name) in &conn.gemini_models {
                let mut item = PopoverItem::new(format!("{}:{id}", conn.id), name)
                    .with_group(&conn.name)
                    .with_leading(crate::components::PopoverLeading::ColorLogo(
                        "gemini-color".into(),
                    ));
                item.keywords = format!("{} {id}", conn.name);
                items.push(item);
            }
        }
    }
    items
}

fn speech_picker(
    id: (&'static str, usize),
    list: &Entity<ListPopoverList>,
    busy: bool,
    button: gpui_kit::base::Button,
) -> AnyElement {
    // The popover handles clicks independently of the button inside it.
    if busy {
        return button.disabled(true).into_any_element();
    }
    list_popover(id, list, Anchor::TopLeft, move |_, _, _| {
        button.into_any_element()
    })
    .into_any_element()
}

impl SettingsView {
    pub(in crate::settings) fn speech_page(
        &mut self,
        settings: &SettingsFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.speech_state.is_none() {
            self.speech_state = Some(SpeechState::new(window, cx));
            self.refresh_os_voices(false, cx);
        }

        let p = self.palette;
        let scheme = self.scheme;
        let mut routes = load_routes(settings);
        let os_voices_map = load_os_voices(settings);
        let extra_langs = load_extra_languages(settings);

        let mut lang_codes: Vec<String> =
            DEFAULT_LANG_CODES.iter().map(|s| (*s).to_owned()).collect();
        for code in extra_langs {
            if !lang_codes.contains(&code) {
                lang_codes.push(code);
            }
        }

        let Some(speech_ctrl) = self.speech.clone() else {
            return empty_note(ui_text!("settings.speech.speech_page.speech_feature"), &p)
                .into_any_element();
        };

        let mut connections = speech_ctrl.read(cx).connections(settings);
        connections.sort_by_cached_key(|c| c.name.to_lowercase());
        for conn in &mut connections {
            conn.gemini_models
                .sort_by_cached_key(|(_, name)| name.to_lowercase());
        }
        routes.retain(|code, route| {
            connections
                .iter()
                .find(|c| c.id == route.connection_id)
                .is_none_or(|c| c.supports_language(code))
        });
        let mut engine_labels = Vec::with_capacity(lang_codes.len());

        let preview = lang_codes
            .iter()
            .find(|code| speech_ctrl.read(cx).is_busy(&format!("test-{code}")));
        let preview_route = preview.and_then(|code| routes.get(code));

        // Ensure per-row state and populate ListPopover items cleanly.
        let (preset_items, voice_lists) = {
            let ctrl_ref = speech_ctrl.read(cx);
            let mut preset_items = Vec::new();
            for group_id in ["api", "windows"] {
                let start = preset_items.len();
                let group_label = if group_id == "api" {
                    ui_text!("settings.speech.speech_page.api_connection")
                } else {
                    ui_text!("settings.speech.speech_page.windows_app_voice")
                };
                for engine in ctrl_ref.engines().iter().filter(|e| e.group == group_id) {
                    for preset in &engine.presets {
                        if preset_added(preset, &connections) {
                            continue;
                        }
                        preset_items.push(
                            PopoverItem::new(&preset.name, &preset.name).with_group(group_label),
                        );
                    }
                }
                preset_items[start..].sort_by_cached_key(|item| item.label.to_lowercase());
            }
            let mut voice_lists = Vec::with_capacity(lang_codes.len());
            for code in &lang_codes {
                let mut voice_items = Vec::new();
                let route = routes.get(code.as_str());
                if let Some(route) = route
                    && let Some(conn) = connections.iter().find(|c| c.id == route.connection_id)
                    && let Some(cached) = ctrl_ref.voices_for_connection(conn)
                {
                    for voice in voices_for_lang(cached, code) {
                        voice_items.push(PopoverItem::new(&voice.id, &voice.label));
                    }
                }
                voice_lists.push((voice_items, route.and_then(|route| route.voice_id.clone())));
            }
            (preset_items, voice_lists)
        };

        {
            let st = self.speech_state.as_mut().expect("speech state");
            st.add_conn_list
                .update(cx, |list, cx| list.sync(preset_items, None, None, p, cx));

            let used_set: HashSet<&str> = lang_codes.iter().map(String::as_str).collect();
            let mut add_lang_items: Vec<PopoverItem> = LANGUAGES
                .iter()
                .filter(|lang| !used_set.contains(lang.code))
                .map(|lang| {
                    let mut item =
                        PopoverItem::new(lang.code, crate::i18n::language_display_name(lang));
                    item.keywords = crate::i18n::language_search_keywords(lang);
                    match lang.flag {
                        Some(flag) => item.with_flag(flag),
                        None => item,
                    }
                })
                .collect();
            add_lang_items.sort_by_cached_key(|item| item.label.to_lowercase());
            st.add_lang_list
                .update(cx, |list, cx| list.sync(add_lang_items, None, None, p, cx));

            for (code, (voice_items, selected_voice)) in lang_codes.iter().zip(voice_lists) {
                st.ensure_language_widgets(code, settings, window, cx);
                let busy = preview == Some(code);
                for input in [st.manual_voice_inputs.get(code), st.sample_inputs.get(code)]
                    .into_iter()
                    .flatten()
                {
                    input.update(cx, |state, cx| state.set_disabled(busy, cx));
                }
                let route = routes.get(code);
                let active_conn =
                    route.and_then(|r| connections.iter().find(|c| c.id == r.connection_id));
                let selected = match (active_conn, route) {
                    (Some(conn), Some(route)) if !conn.gemini_models.is_empty() => format!(
                        "{}:{}",
                        conn.id,
                        conn.selected_model(route).unwrap_or_default()
                    ),
                    (Some(conn), _) => conn.id.clone(),
                    _ => "__os__".into(),
                };
                let engine_options = engine_items(&connections, code);
                let label = engine_options
                    .iter()
                    .find(|item| item.id == selected)
                    .unwrap_or(&engine_options[0])
                    .label
                    .clone();
                let list = &st.row_engine_lists[code];
                list.update(cx, |list, cx| {
                    list.sync(engine_options, Some(selected), None, p, cx)
                });
                engine_labels.push(label);
                if let Some(v_list) = st.row_voice_lists.get(code) {
                    v_list.update(cx, |list, cx| {
                        list.sync(voice_items, selected_voice, None, p, cx);
                    });
                }
            }
        }

        // Check if ConnectionEditor subpage is open.
        if self
            .speech_state
            .as_ref()
            .is_some_and(|st| st.editor.is_some())
        {
            return self.speech_editor_subpage(&speech_ctrl, cx);
        }

        let rate = settings
            .extra
            .get("ttsRate")
            .and_then(Value::as_f64)
            .unwrap_or(1.0);
        let rate_idx = rate_index(rate);

        let ctrl_read = speech_ctrl.read(cx);
        let st = self.speech_state.as_ref().expect("speech state");
        // 1. Speed section
        let speed_card = group_surface(&p).child(
            group_row(&p, false)
                .child(row_copy(ui_text!("settings.speech.speech_rate"), None, &p))
                .child(
                    mumo_select(
                        "speech-rate",
                        RATES
                            .iter()
                            .map(|(label, rate)| SelectOption::new(rate.to_string(), *label))
                            .collect(),
                        RATES[rate_idx].1.to_string(),
                        &p,
                        self.scheme,
                    )
                    .size(SelectSize::Sm)
                    .disabled(preview.is_some())
                    .width(112.)
                    .anchor(Anchor::TopRight)
                    .accessibility_label(ui_text!("settings.speech.speech_rate"))
                    .on_change(cx.listener(|this, value: &String, _, cx| {
                        if let Ok(rate) = value.parse::<f64>() {
                            this.set_extra(SettingsChange::Speech, "ttsRate", rate, cx);
                        }
                    })),
                ),
        );

        // 2. Connections section
        let conn_heading = section_heading()
            .child(row_copy(
                ui_text!("settings.speech.speech_page.speech"),
                Some(ui_text!("settings.speech.speech_page.api_app_voice")),
                &p,
            ))
            .child(
                list_popover(
                    "speech-add-connection",
                    &st.add_conn_list,
                    Anchor::TopRight,
                    move |_open, _, _| {
                        mumo_button(
                            "speech-add-conn-btn",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(icon(I::Plus, 15.))
                        .child(ui_text!("settings.speech.add_connection"))
                        .into_any_element()
                    },
                )
                .into_any_element(),
            );
        let mut conn_card = group_surface(&p);

        if connections.is_empty() {
            conn_card = conn_card.child(empty_note(
                ui_text!("settings.speech.speech_page.speech_connection_add"),
                &p,
            ));
        } else {
            for (index, conn) in connections.iter().enumerate() {
                let engine_meta = ctrl_read.engine_meta(&conn.kind);
                let label_text = engine_meta.map_or(conn.kind.as_str(), |m| m.label.as_str());
                let show_kind =
                    engine_meta.is_some_and(|m| m.always_show_label || m.label != conn.name);
                let subtitle = [
                    show_kind.then_some(label_text),
                    conn.url.as_deref().filter(|u| !u.is_empty()),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
                let edit_conn = conn.clone();
                let testing = preview_route.is_some_and(|route| route.connection_id == conn.id);

                conn_card = conn_card.child(
                    group_row(&p, index > 0)
                        .child(row_copy(
                            conn.name.clone(),
                            (!subtitle.is_empty()).then_some(subtitle.as_str()),
                            &p,
                        ))
                        .when(conn.gemini_provider_id.is_none(), |row| {
                            row.child(with_tooltip(
                                mumo_icon_button(
                                    SharedString::from(format!("speech-edit-conn-{index}")),
                                    I::PencilSimple,
                                    ui_text!("settings.speech.speech_page.connection_edit"),
                                    ButtonSize::IconSm,
                                    &p,
                                )
                                .disabled(testing)
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.open_speech_editor(
                                            edit_conn.clone(),
                                            true,
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                                SharedString::from(format!("speech-edit-tip-{index}")),
                                ui_text!("settings.speech.speech_page.connection_edit"),
                                &p,
                            ))
                        }),
                );
            }
        }

        // 3. Language voice assignments section
        let lang_heading = section_heading()
            .child(row_copy(
                ui_text!("settings.speech.speech_page.language_voice"),
                Some(ui_text!("settings.speech.speech_page.language_voice_desc")),
                &p,
            ))
            .child(
                list_popover(
                    "speech-add-language",
                    &st.add_lang_list,
                    Anchor::TopRight,
                    move |_open, _, _| {
                        mumo_button(
                            "speech-add-lang-btn",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(icon(I::Plus, 15.))
                        .child(ui_text!("settings.speech.add_language"))
                        .into_any_element()
                    },
                )
                .into_any_element(),
            );
        let mut lang_card = group_surface(&p);

        let viewport_width = f32::from(window.viewport_size().width);
        let settings_width =
            (viewport_width - if viewport_width < 640. { 32. } else { 40. }).min(960.);
        let page_width = settings_width - 48. - if viewport_width < 768. { 0. } else { 224. };
        let stacked = page_width < 576.;

        for (index, code) in lang_codes.iter().enumerate() {
            let lang_info = find_lang_by_code(code);
            let lang_name =
                lang_info.map_or(code.as_str(), |l| crate::i18n::language_display_name(l));
            let flag_code = lang_info.and_then(|l| l.flag);
            let is_extra = !DEFAULT_LANG_CODES.contains(&code.as_str());

            let route = routes.get(code.as_str());
            let active_conn =
                route.and_then(|r| connections.iter().find(|c| c.id == r.connection_id));
            let active_meta = active_conn.and_then(|c| ctrl_read.engine_meta(&c.kind));
            let manual_voice = active_meta.is_some_and(|m| m.voice_mode == "manual");
            let engine_controls = active_meta.is_some_and(|m| !m.needs_voice_selection());

            let slot_id = format!("test-{code}");
            let status = ctrl_read.status(&slot_id);
            let busy = preview == Some(code);

            let effective_os_voices: &[Voice] = match &st.os_voices {
                OsVoicesStatus::Loaded(voices) => voices.as_slice(),
                OsVoicesStatus::Loading => ctrl_read.system_voices(),
                OsVoicesStatus::Failed => &[],
            };
            let os_voices = voices_for_lang(effective_os_voices, code);
            let os_availability =
                classify_os_voice_availability(&st.os_voices, ctrl_read.system_voices(), code);
            let sample_preset = sample_text(code);
            let test_text = if !sample_preset.is_empty() {
                sample_preset.to_owned()
            } else {
                st.sample_inputs
                    .get(code)
                    .map(|input| input.read(cx).value().trim().to_owned())
                    .unwrap_or_default()
            };
            let has_usable_route = match (active_conn, route) {
                (Some(conn), Some(route)) => ctrl_read.route_available(conn, route, code),
                _ => os_availability == VoiceAvailability::Available,
            };
            let can_test = busy || (!test_text.trim().is_empty() && has_usable_route);
            let code_play = code.clone();
            let slot_play = slot_id.clone();
            let text_play = test_text.clone();
            let code_del = code.clone();

            let mut controls_col = div().flex().flex_col().flex_1().min_w_0().gap(px(8.));
            let mut choices = div()
                .flex()
                .flex_1()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap(px(8.));
            if !connections.is_empty() {
                let list = &st.row_engine_lists[code];
                let label = engine_labels[index].clone();
                let accessible = ui_fmt!(
                    "settings.speech.speech_page.accessible_name",
                    lang_name = lang_name
                );
                let button = mumo_button(
                    ("speech-engine-btn", index),
                    ButtonVariant::Outline,
                    ButtonSize::Sm,
                    &p,
                )
                .w_full()
                .justify_between()
                .accessibility_label(accessible)
                .child(div().min_w_0().truncate().child(label))
                .child(icon(I::CaretDown, 12.));
                choices = choices.child(voice_select_slot().child(speech_picker(
                    ("speech-engine", index),
                    list,
                    busy,
                    button,
                )));
            }

            if active_conn.is_none() {
                let voice_control = match os_availability {
                    VoiceAvailability::Loading => div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .h(px(32.))
                        .rounded_full()
                        .border_1()
                        .border_dashed()
                        .border_color(crate::motion::rgba_alpha(p.foreground, 0.25))
                        .px(px(12.))
                        .text_size(px(12.))
                        .text_color(rgb(p.muted_foreground.rgb()))
                        .child(
                            div()
                                .truncate()
                                .child(ui_text!("settings.speech.speech_page.os_voice_loading")),
                        )
                        .into_any_element(),
                    VoiceAvailability::FetchFailed => div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .h(px(32.))
                        .rounded_full()
                        .border_1()
                        .border_color(crate::motion::rgba_alpha(p.destructive, 0.45))
                        .px(px(12.))
                        .text_size(px(12.))
                        .text_color(rgb(p.destructive.rgb()))
                        .child(
                            div()
                                .truncate()
                                .child(ui_text!("settings.speech.speech_page.os_voice_error")),
                        )
                        .child(
                            mumo_button(
                                ("speech-os-retry", index),
                                ButtonVariant::Ghost,
                                ButtonSize::Xs,
                                &p,
                            )
                            .disabled(busy)
                            .child(ui_text!("settings.speech.speech_page.os_voice_retry"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_os_voices(true, cx);
                            })),
                        )
                        .into_any_element(),
                    VoiceAvailability::NotInstalled => div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .h(px(32.))
                        .rounded_full()
                        .border_1()
                        .border_dashed()
                        .border_color(crate::motion::rgba_alpha(p.foreground, 0.25))
                        .px(px(12.))
                        .text_size(px(12.))
                        .text_color(rgb(p.muted_foreground.rgb()))
                        .child(
                            div()
                                .truncate()
                                .child(ui_text!("settings.speech.speech_page.voice_none_for_lang")),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(p.status.warn.color.rgb()))
                                .child(icon(I::Warning, 16.)),
                        )
                        .into_any_element(),
                    VoiceAvailability::Available => {
                        let default_voice = SelectOption::new(
                            "__os_default__",
                            ui_text!("settings.speech.speech_page.label"),
                        );
                        let selected = os_voices_map
                            .get(code)
                            .filter(|id| os_voices.iter().any(|voice| &voice.id == *id))
                            .map_or(default_voice.value.as_str(), String::as_str)
                            .to_owned();
                        let options = std::iter::once(default_voice)
                            .chain(
                                os_voices
                                    .iter()
                                    .map(|voice| SelectOption::new(&voice.id, &voice.label)),
                            )
                            .collect();
                        let code_voice = code.clone();
                        mumo_select(("speech-os-voice", index), options, selected, &p, scheme)
                            .size(SelectSize::Sm)
                            .disabled(busy)
                            .w_full(true)
                            .accessibility_label(ui_fmt!(
                                "settings.speech.speech_page.voice_3",
                                lang_name = lang_name
                            ))
                            .on_change(cx.listener(move |this, id: &String, _, cx| {
                                this.speech_set_row_voice(&code_voice, id, cx);
                            }))
                            .into_any_element()
                    }
                };
                choices = choices.child(voice_select_slot().child(voice_control));
            }

            if let Some(conn) = active_conn
                && !engine_controls
            {
                let voice_list = st.row_voice_lists.get(code).expect("row voice list");
                let voice_label = route
                    .and_then(|route| route.voice_label.clone().or_else(|| route.voice_id.clone()))
                    .unwrap_or_else(|| ui_text!("settings.speech.speech_page.voice_select").into());
                if ctrl_read
                    .voices_for_connection(conn)
                    .is_some_and(|voices| !voices_for_lang(voices, code).is_empty())
                {
                    let button = mumo_button(
                        ("speech-voice-btn", index),
                        ButtonVariant::Outline,
                        ButtonSize::Sm,
                        &p,
                    )
                    .w_full()
                    .justify_between()
                    .accessibility_label(ui_fmt!(
                        "settings.speech.speech_page.voice_3",
                        lang_name = lang_name
                    ))
                    .child(div().min_w_0().truncate().child(voice_label))
                    .child(icon(I::CaretDown, 12.));
                    choices = choices.child(speech_picker(
                        ("speech-voice-pop", index),
                        voice_list,
                        busy,
                        button,
                    ));
                }
            }

            controls_col = controls_col.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(choices)
                    .child(with_tooltip(
                        mumo_icon_button(
                            ("speech-test", index),
                            if busy { I::Stop } else { I::SpeakerHigh },
                            format!(
                                "{lang_name}{}",
                                if busy {
                                    ui_text!("settings.speech.speech_page.label_2")
                                } else {
                                    ui_text!("settings.speech.speech_page.label_3")
                                }
                            ),
                            ButtonSize::IconSm,
                            &p,
                        )
                        .disabled(!can_test)
                        .when(!can_test, |button| button.opacity(0.50))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let settings = this.store.snapshot();
                            if let Some(ctrl) = &this.speech {
                                ctrl.update(cx, |c, cx| {
                                    c.toggle_speak(
                                        slot_play.clone(),
                                        text_play.clone(),
                                        code_play.clone(),
                                        &settings,
                                        cx,
                                    );
                                });
                            }
                        })),
                        ("speech-test-tip", index),
                        if busy {
                            ui_text!("settings.speech.speech_page.label_4")
                        } else if !has_usable_route {
                            ui_text!("settings.speech.speech_page.voice_none_for_lang")
                        } else {
                            ui_text!("settings.speech.speech_page.label_5")
                        },
                        &p,
                    ))
                    .when(is_extra, |row| {
                        row.child(with_tooltip(
                            mumo_button(
                                ("speech-rem-lang", index),
                                ButtonVariant::Destructive,
                                ButtonSize::IconSm,
                                &p,
                            )
                            .accessibility_label(ui_text!(
                                "settings.speech.speech_page.language_delete"
                            ))
                            .disabled(busy)
                            .child(icon(I::Trash, 16.))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.speech_remove_language(&code_del, cx);
                                },
                            )),
                            ("speech-rem-tip", index),
                            ui_text!("common.delete"),
                            &p,
                        ))
                    }),
            );

            if let Some(conn) = active_conn
                && !engine_controls
            {
                let loading = ctrl_read.is_loading_voices(&conn.id);
                let fetch_error = ctrl_read.voice_error(&conn.id);
                let cached = ctrl_read.voices_for_connection(conn);
                let availability =
                    classify_connection_voice_availability(loading, fetch_error, cached, code);
                if conn.built_in_voices().is_none() {
                    let conn_fetch = conn.clone();
                    let ctrl_fetch = speech_ctrl.clone();
                    controls_col = controls_col.child(
                        div().flex().child(
                            mumo_button(
                                ("speech-reload-voices", index),
                                ButtonVariant::Outline,
                                ButtonSize::Sm,
                                &p,
                            )
                            .child(if loading {
                                ui_text!("settings.speech.speech_page.label_6")
                            } else if fetch_error.is_some() {
                                ui_text!("settings.speech.speech_page.voice_4")
                            } else {
                                ui_text!("settings.speech.speech_page.voice_5")
                            })
                            .disabled(busy || loading)
                            .on_click(move |_, _, cx| {
                                ctrl_fetch
                                    .update(cx, |c, cx| c.fetch_voices(conn_fetch.clone(), cx));
                            }),
                        ),
                    );
                }
                if availability == VoiceAvailability::FetchFailed {
                    controls_col = controls_col.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.destructive.rgb()))
                            .child(ui_text!("settings.speech.speech_page.voice_fetch_error")),
                    );
                } else if cached.is_some() && availability == VoiceAvailability::NotInstalled {
                    controls_col = controls_col.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(ui_text!("settings.speech.speech_page.voice_none_for_lang")),
                    );
                }
            } else if engine_controls {
                controls_col = controls_col.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(p.muted_foreground.rgb()))
                        .child(ui_text!("settings.speech.speech_page.label_7")),
                );
            }

            if manual_voice && let Some(manual_input) = st.manual_voice_inputs.get(code) {
                controls_col = controls_col.child(input_shell(&p, Input::new(manual_input)));
            }
            if sample_preset.is_empty()
                && let Some(sample_input) = st.sample_inputs.get(code)
            {
                controls_col = controls_col.child(input_shell(&p, Input::new(sample_input)));
            }
            if let Some(SpeechPlaybackState::Sent) = status {
                controls_col = controls_col.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(p.muted_foreground.rgb()))
                        .child(ui_text!("settings.speech.speech_page.app_send_done")),
                );
            }

            let left_col = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .when(!stacked, |col| {
                    col.w(gpui_kit::relative(1. / 3.))
                        .min_w(px(144.))
                        .min_h(px(32.))
                })
                .flex_shrink_0()
                .when_some(
                    flag_code.and_then(|code| flag_image(code, 32)),
                    |row, image| {
                        row.child(
                            img(image)
                                .w(px(16.))
                                .h(px(16.))
                                .rounded_full()
                                .flex_shrink_0(),
                        )
                    },
                )
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .child(SharedString::from(lang_name.to_owned())),
                );

            lang_card = lang_card.child(
                group_row(&p, index > 0)
                    .items_start()
                    .when(stacked, |row| row.flex_col().items_stretch())
                    .child(left_col)
                    .child(controls_col),
            );
        }

        let _ = find_language;
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(speed_card)
            .child(settings_group(lang_heading, lang_card))
            .child(settings_group(conn_heading, conn_card))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aniwaffle_is_only_offered_for_japanese_and_english() {
        let conn = SavedTtsConnection::from_json(&serde_json::json!({
            "id":"aw", "kind":"aniwaffle", "name":"Aniwaffle"
        }))
        .unwrap();
        for code in ["ja", "en", "ja-JP", "EN-US"] {
            assert!(conn.supports_language(code));
        }
        for code in ["ko", "zh-CN", "fr", ""] {
            assert!(!conn.supports_language(code));
        }
    }

    #[test]
    fn presets_match_the_connection_without_hiding_other_voicevox_servers() {
        let conn = SavedTtsConnection::from_json(&serde_json::json!({
            "id":"a", "kind":"voicevox", "name":"Custom", "url":"http://127.0.0.1:50021/"
        }))
        .unwrap();
        let mut preset = SpeechPreset {
            name: "VOICEVOX".into(),
            kind: "voicevox".into(),
            url: Some("http://127.0.0.1:50021".into()),
            model: None,
        };
        assert!(preset_added(&preset, std::slice::from_ref(&conn)));
        preset.url = Some("http://127.0.0.1:50121".into());
        assert!(!preset_added(&preset, &[conn]));
    }

    #[test]
    fn renamed_preset_stays_hidden_after_reload() {
        let preset = SpeechPreset {
            name: "OpenAI".into(),
            kind: "speech_api".into(),
            url: Some("https://api.openai.com/v1".into()),
            model: None,
        };
        let mut conn = SavedTtsConnection::from_json(&serde_json::json!({
            "id":"x","name":"Custom","kind":"speech_api","url":"https://api.openai.com/v1/"
        }))
        .unwrap();
        assert!(preset_added(&preset, std::slice::from_ref(&conn)));
        conn.preset_id = Some(preset.id().into());
        conn.url = Some("https://example.com/v1".into());
        assert!(preset_added(
            &preset,
            &[SavedTtsConnection::from_json(&conn.to_json()).unwrap()]
        ));
    }
}
