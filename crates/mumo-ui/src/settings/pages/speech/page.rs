use super::*;
use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};

fn preset_added(preset: &SpeechPreset, connections: &[SavedTtsConnection]) -> bool {
    connections.iter().any(|conn| {
        if conn.kind != preset.kind.id() {
            return false;
        }
        if let Some(id) = &conn.preset_id {
            return id == preset.id();
        }
        // Legacy compatible providers may share a protocol but not an endpoint or model.
        let saved = conn
            .url
            .as_deref()
            .unwrap_or_default()
            .trim_end_matches('/');
        if preset.kind == Engine::SpeechApi {
            let same_name = conn.name == preset.name;
            let same_url = preset
                .url
                .is_some_and(|url| !saved.is_empty() && saved == url.trim_end_matches('/'));
            let same_model = match (preset.model, conn.model.as_deref()) {
                (Some(expected), Some(actual)) => expected == actual,
                (Some(_), None) => same_name,
                (None, _) => true,
            };
            return (same_name || same_url) && same_model;
        }
        if conn.name == preset.name {
            return true;
        }
        preset
            .url
            .is_none_or(|url| saved == url.trim_end_matches('/'))
    })
}

fn engine_items(connections: &[SavedTtsConnection], code: &str) -> Vec<PopoverItem> {
    let mut items = vec![PopoverItem::new(
        "__os__",
        ui_text!("settings.speech.language_voices.voice"),
    )];
    let mut grouped = Vec::new();
    for conn in connections.iter().filter(|c| c.supports_language(code)) {
        if conn.models.is_empty() {
            items.push(PopoverItem::new(&conn.id, &conn.name));
            continue;
        }
        if conn.offers_provider_default() {
            grouped.push(
                PopoverItem::new(
                    &conn.id,
                    ui_text!("settings.speech.language_voices.default_model"),
                )
                .with_group(&conn.name),
            );
        }
        for model in &conn.models {
            let mut item = PopoverItem::new(format!("{}:{}", conn.id, model.id), &model.name)
                .with_group(&conn.name);
            if conn.kind == "gemini" {
                item = item.with_leading(crate::components::PopoverLeading::ColorLogo(
                    "gemini-color".into(),
                ));
            }
            item.keywords = format!("{} {}", conn.name, model.id);
            grouped.push(item);
        }
    }
    // Ungrouped rows after a heading would look like models of the preceding provider.
    items.extend(grouped);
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
    list_popover(id, list, Anchor::TopLeft, move |open, focus| {
        button.popover_trigger(open, focus).into_any_element()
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
            self.refresh_os_voices(cx);
        }

        let p = self.palette;
        let Some(speech_ctrl) = self.speech.clone() else {
            return empty_note(
                ui_text!("settings.speech.language_voices.speech_feature"),
                &p,
            )
            .into_any_element();
        };

        // Return early for ConnectionEditor before syncing main-page lists and row inputs.
        if self
            .speech_state
            .as_ref()
            .is_some_and(|st| st.editor.is_some())
        {
            return self.speech_editor_subpage(&speech_ctrl, cx);
        }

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

        let mut connections = speech_ctrl.read(cx).connections(settings);
        connections.sort_by_cached_key(|c| c.name.to_lowercase());
        routes.retain(|code, route| {
            connections
                .iter()
                .find(|c| c.id == route.connection_id)
                .is_none_or(|c| c.supports_language(code))
        });

        let preview = lang_codes
            .iter()
            .find(|code| speech_ctrl.read(cx).is_busy(&format!("test-{code}")))
            .cloned();
        let preview_conn_id = preview
            .as_deref()
            .and_then(|code| routes.get(code))
            .map(|route| route.connection_id.as_str());

        let engine_labels = self.sync_speech_lists(
            &speech_ctrl,
            &connections,
            &routes,
            &lang_codes,
            preview.as_deref(),
            window,
            cx,
        );

        let rate = settings
            .extra
            .get("ttsRate")
            .and_then(Value::as_f64)
            .unwrap_or(1.0);
        let rate_idx = rate_index(rate);

        let speed_card = self.speech_speed_section(rate_idx, preview.is_some(), cx);
        let lang_section = self.speech_languages_section(
            &speech_ctrl,
            &connections,
            &routes,
            &os_voices_map,
            &lang_codes,
            &engine_labels,
            preview.as_deref(),
            window,
            cx,
        );
        let conn_section =
            self.speech_connections_section(&speech_ctrl, &connections, preview_conn_id, cx);

        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(speed_card)
            .child(lang_section)
            .child(conn_section)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_speech_lists(
        &mut self,
        speech_ctrl: &Entity<SpeechController>,
        connections: &[SavedTtsConnection],
        routes: &HashMap<String, SavedTtsRoute>,
        lang_codes: &[String],
        preview: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<String> {
        let p = self.palette;
        let (preset_items, voice_lists) = {
            let ctrl_ref = speech_ctrl.read(cx);
            let mut preset_items = Vec::new();
            let group_label = ui_text!("settings.speech.language_voices.api_connection");
            for preset in ctrl_ref.presets() {
                if !preset_added(&preset, connections) {
                    preset_items
                        .push(PopoverItem::new(preset.id(), preset.name).with_group(group_label));
                }
            }
            preset_items.sort_by_cached_key(|item| item.label.to_lowercase());
            let mut voice_lists = Vec::with_capacity(lang_codes.len());
            for code in lang_codes {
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

        let mut engine_labels = Vec::with_capacity(lang_codes.len());
        let st = self.speech_state.as_mut().expect("speech state");
        st.add_conn_list
            .update(cx, |list, cx| list.sync(preset_items, None, None, p, cx));

        let used_set: HashSet<&str> = lang_codes.iter().map(String::as_str).collect();
        st.retain_languages(&used_set);
        let locale = crate::i18n::current_locale_id();
        if st.engine_list_locale != locale {
            st.engine_list_locale = locale;
            for list in st.row_engine_lists.values() {
                list.update(cx, |list, cx| {
                    list.set_search_title(ui_text!("settings.models.model"), window, cx);
                });
            }
        }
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
            let route = routes.get(code);
            let active_conn =
                route.and_then(|r| connections.iter().find(|c| c.id == r.connection_id));
            let ctrl = speech_ctrl.read(cx);
            let manual_route = route.filter(|_| {
                active_conn.is_some_and(|conn| {
                    ctrl.engine_meta(&conn.kind).is_some_and(|meta| {
                        allows_voice_input(
                            meta,
                            ctrl.voice_error(conn).is_some(),
                            ctrl.voices_for_connection(conn),
                        )
                    })
                })
            });
            let busy = preview == Some(code.as_str())
                || active_conn.is_some_and(|conn| ctrl.is_loading_voices(conn));
            st.ensure_language_widgets(code, manual_route, window, cx);
            for input in [st.manual_voice_inputs.get(code), st.sample_inputs.get(code)]
                .into_iter()
                .flatten()
            {
                input.update(cx, |state, cx| state.set_disabled(busy, cx));
            }
            let model = active_conn.zip(route).and_then(|(conn, route)| {
                if conn.supports_model_discovery() {
                    return conn.selected_model(route);
                }
                if conn.models.is_empty() {
                    return None;
                }
                conn.selected_model(route)
                    .or_else(|| conn.models.first().map(|m| m.id.as_str()))
            });
            let selected = match (active_conn, model) {
                (Some(conn), Some(id)) => format!("{}:{id}", conn.id),
                (Some(conn), _) => conn.id.clone(),
                _ => "__os__".into(),
            };
            let engine_options = engine_items(connections, code);
            let label = engine_options
                .iter()
                .find(|item| item.id == selected)
                .map(|item| item.label.clone())
                .unwrap_or_else(|| model.unwrap_or(&engine_options[0].label).to_owned());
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
        engine_labels
    }

    fn speech_speed_section(
        &self,
        rate_idx: usize,
        preview_active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        group_surface(&p)
            .child(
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
                        .disabled(preview_active)
                        .width(112.)
                        .anchor(Anchor::TopRight)
                        .accessibility_label(ui_text!("settings.speech.speech_rate"))
                        .on_change(cx.listener(
                            |this, value: &String, _, cx| {
                                if let Ok(rate) = value.parse::<f64>() {
                                    this.set_extra(SettingsChange::Speech, "ttsRate", rate, cx);
                                }
                            },
                        )),
                    ),
            )
            .into_any_element()
    }

    fn speech_connections_section(
        &self,
        speech_ctrl: &Entity<SpeechController>,
        connections: &[SavedTtsConnection],
        preview_conn_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let ctrl_read = speech_ctrl.read(cx);
        let st = self.speech_state.as_ref().expect("speech state");

        let conn_heading = section_heading()
            .child(row_copy(
                ui_text!("settings.speech.language_voices.speech"),
                Some(ui_text!("settings.speech.language_voices.api_app_voice")),
                &p,
            ))
            .child(
                list_popover(
                    "speech-add-connection",
                    &st.add_conn_list,
                    Anchor::TopRight,
                    move |open, focus| {
                        mumo_button(
                            "speech-add-conn-btn",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .popover_trigger(open, focus)
                        .child(icon(I::Plus, 15.))
                        .text_label(ui_text!("settings.speech.add_connection"))
                        .into_any_element()
                    },
                )
                .into_any_element(),
            );
        let mut conn_card = group_surface(&p);

        if connections.is_empty() {
            conn_card = conn_card.child(empty_note(
                ui_text!("settings.speech.language_voices.speech_connection_add"),
                &p,
            ));
        } else {
            for (index, conn) in connections.iter().enumerate() {
                let engine_meta = ctrl_read.engine_meta(&conn.kind);
                let label_text = match Engine::from_id(&conn.kind) {
                    Some(Engine::SpeechApi) => ui_text!("settings.speech.engine.speech_api"),
                    Some(Engine::Voicevox) => ui_text!("settings.speech.engine.voicevox"),
                    _ => engine_meta.map_or(conn.kind.as_str(), |m| m.label),
                };
                let show_kind =
                    engine_meta.is_some_and(|m| m.always_show_label || label_text != conn.name);
                let subtitle = [
                    show_kind.then_some(label_text),
                    conn.url.as_deref().filter(|u| !u.is_empty()),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
                let edit_conn = conn.clone();
                let testing = preview_conn_id == Some(conn.id.as_str());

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
                                    ui_text!("settings.speech.language_voices.connection_edit"),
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
                                ui_text!("settings.speech.language_voices.connection_edit"),
                                &p,
                            ))
                        }),
                );
            }
        }

        settings_group(conn_heading, conn_card).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn speech_languages_section(
        &self,
        speech_ctrl: &Entity<SpeechController>,
        connections: &[SavedTtsConnection],
        routes: &HashMap<String, SavedTtsRoute>,
        os_voices_map: &HashMap<String, String>,
        lang_codes: &[String],
        engine_labels: &[String],
        preview: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let st = self.speech_state.as_ref().expect("speech state");

        let lang_heading = section_heading()
            .child(row_copy(
                ui_text!("settings.speech.language_voices.language_voice"),
                Some(ui_text!(
                    "settings.speech.language_voices.language_voice_desc"
                )),
                &p,
            ))
            .child(
                list_popover(
                    "speech-add-language",
                    &st.add_lang_list,
                    Anchor::TopRight,
                    move |open, focus| {
                        mumo_button(
                            "speech-add-lang-btn",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .popover_trigger(open, focus)
                        .child(icon(I::Plus, 15.))
                        .text_label(ui_text!("settings.speech.add_language"))
                        .into_any_element()
                    },
                )
                .into_any_element(),
            );

        let viewport_width = f32::from(window.viewport_size().width);
        let settings_width =
            (viewport_width - if viewport_width < 640. { 32. } else { 40. }).min(960.);
        let page_width = settings_width - 48. - if viewport_width < 768. { 0. } else { 224. };
        let stacked = page_width < 576.;

        let mut lang_card = group_surface(&p);
        for (index, code) in lang_codes.iter().enumerate() {
            lang_card = lang_card.child(self.speech_language_row(
                index,
                code,
                &engine_labels[index],
                stacked,
                speech_ctrl,
                connections,
                routes.get(code.as_str()),
                os_voices_map,
                preview,
                cx,
            ));
        }

        settings_group(lang_heading, lang_card).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn speech_language_row(
        &self,
        index: usize,
        code: &str,
        engine_label: &str,
        stacked: bool,
        speech_ctrl: &Entity<SpeechController>,
        connections: &[SavedTtsConnection],
        route: Option<&SavedTtsRoute>,
        os_voices_map: &HashMap<String, String>,
        preview: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let ctrl_read = speech_ctrl.read(cx);
        let st = self.speech_state.as_ref().expect("speech state");

        let lang_info = find_lang_by_code(code);
        let lang_name = lang_info.map_or(code, |l| crate::i18n::language_display_name(l));
        let flag_code = lang_info.and_then(|l| l.flag);
        let is_extra = !DEFAULT_LANG_CODES.contains(&code);

        let active_conn = route.and_then(|r| connections.iter().find(|c| c.id == r.connection_id));
        let (os_status, system_voices) = ctrl_read.system_voice_snapshot();
        let os_voices = if active_conn.is_none() {
            voices_for_lang(&system_voices, code)
        } else {
            Vec::new()
        };
        let os_availability = classify_os_voice_availability(os_status, !os_voices.is_empty());
        let loading = match active_conn {
            Some(conn) => ctrl_read.is_loading_voices(conn),
            None => os_status == OsVoicesStatus::Loading,
        };
        let busy = preview == Some(code);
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
        let can_test = busy || (!loading && !test_text.trim().is_empty() && has_usable_route);
        let code_play = code.to_owned();
        let slot_play = format!("test-{code}");
        let text_play = test_text;
        let code_del = code.to_owned();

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
            let accessible = ui_fmt!(
                "settings.speech.language_voices.engine_accessible_name",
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
            .child(div().min_w_0().truncate().child(engine_label.to_owned()))
            .child(icon(I::CaretDown, 12.));
            choices = choices.child(voice_select_slot().child(speech_picker(
                ("speech-engine", index),
                list,
                busy || active_conn.is_some_and(|conn| ctrl_read.is_loading_models(conn)),
                button,
            )));
        }

        if let Some(conn) = active_conn {
            let voice_list = st.row_voice_lists.get(code).expect("row voice list");
            let voices = ctrl_read.voices_for_connection(conn).unwrap_or_default();
            if !voices_for_lang(voices, code).is_empty()
                || (loading && !st.manual_voice_inputs.contains_key(code))
            {
                let voice_label = route
                    .and_then(|r| r.voice_id.as_deref())
                    .and_then(|id| voices.iter().find(|v| v.id == id))
                    .map(|voice| voice.label.as_str())
                    .or_else(|| {
                        route
                            .filter(|_| loading)
                            .and_then(|r| r.voice_label.as_deref())
                    })
                    .unwrap_or(ui_text!("settings.speech.language_voices.voice_select"));
                let button = mumo_button(
                    ("speech-voice-btn", index),
                    ButtonVariant::Outline,
                    ButtonSize::Sm,
                    &p,
                )
                .w_full()
                .justify_between()
                .accessibility_label(ui_fmt!(
                    "settings.speech.language_voices.external_voice",
                    lang_name = lang_name
                ))
                .child(div().min_w_0().truncate().child(voice_label.to_owned()))
                .child(icon(I::CaretDown, 12.));
                choices = choices.child(voice_select_slot().child(speech_picker(
                    ("speech-voice-pop", index),
                    voice_list,
                    busy || loading,
                    button,
                )));
            }
        } else {
            let voice_control = self.speech_os_voice_control(
                index,
                code,
                lang_name,
                os_availability,
                &os_voices,
                os_voices_map,
                busy,
                loading,
                cx,
            );
            choices = choices.child(voice_select_slot().child(voice_control));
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
                        if busy {
                            ui_fmt!(
                                "settings.speech.playback.stop_accessible",
                                lang_name = lang_name
                            )
                        } else {
                            ui_fmt!(
                                "settings.speech.playback.test_accessible",
                                lang_name = lang_name
                            )
                        },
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
                        ui_text!("settings.speech.playback.stop")
                    } else if !has_usable_route {
                        ui_text!("settings.speech.language_voices.voice_none_for_lang")
                    } else {
                        ui_text!("settings.speech.playback.test")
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
                            "settings.speech.language_voices.language_delete"
                        ))
                        .disabled(busy)
                        .child(icon(I::Trash, 16.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.speech_remove_language(&code_del, cx);
                        })),
                        ("speech-rem-tip", index),
                        ui_text!("common.delete"),
                        &p,
                    ))
                }),
        );

        if let Some(conn) = active_conn {
            controls_col = self.append_speech_connection_notices(
                controls_col,
                index,
                code,
                conn,
                route,
                loading,
                busy,
                speech_ctrl,
                cx,
            );
        }

        if let Some(manual_input) = st.manual_voice_inputs.get(code) {
            controls_col = controls_col.child(input_shell(&p, Input::new(manual_input)));
        }
        if sample_preset.is_empty()
            && let Some(sample_input) = st.sample_inputs.get(code)
        {
            controls_col = controls_col.child(input_shell(&p, Input::new(sample_input)));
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
                    .text_role(TextRole::InteractiveItem)
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .child(SharedString::from(lang_name.to_owned())),
            );

        group_row(&p, index > 0)
            .items_start()
            .when(stacked, |row| row.flex_col().items_stretch())
            .child(left_col)
            .child(controls_col)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn speech_os_voice_control(
        &self,
        index: usize,
        code: &str,
        lang_name: &str,
        os_availability: VoiceAvailability,
        os_voices: &[&Voice],
        os_voices_map: &HashMap<String, String>,
        busy: bool,
        loading: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        match os_availability {
            VoiceAvailability::FetchFailed => mumo_button(
                ("speech-os-retry", index),
                ButtonVariant::Outline,
                ButtonSize::Sm,
                &p,
            )
            .w_full()
            .disabled(busy)
            .child(icon(I::ArrowsClockwise, 14.))
            .text_label(ui_text!("settings.speech.language_voices.os_voice_retry"))
            .on_click(cx.listener(|this, _, _, cx| this.refresh_os_voices(cx)))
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
                .text_role(TextRole::ControlCompact)
                .text_color(rgb(p.muted_foreground.rgb()))
                .child(div().truncate().child(ui_text!(
                    "settings.speech.language_voices.voice_none_for_lang"
                )))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(p.status.warn.color.rgb()))
                        .child(icon(I::Warning, 16.)),
                )
                .into_any_element(),
            VoiceAvailability::Loading | VoiceAvailability::Available => {
                let default_voice = SelectOption::new(
                    "__os_default__",
                    ui_text!("settings.speech.language_voices.os_default"),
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
                let code_voice = code.to_owned();
                mumo_select(
                    ("speech-os-voice", index),
                    options,
                    selected,
                    &p,
                    self.scheme,
                )
                .size(SelectSize::Sm)
                .disabled(busy || loading)
                .w_full(true)
                .accessibility_label(ui_fmt!(
                    "settings.speech.language_voices.os_voice_accessible_name",
                    lang_name = lang_name
                ))
                .on_change(cx.listener(move |this, id: &String, _, cx| {
                    this.speech_set_row_voice(&code_voice, id, cx);
                }))
                .into_any_element()
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn append_speech_connection_notices(
        &self,
        mut controls_col: gpui_kit::Div,
        index: usize,
        code: &str,
        conn: &SavedTtsConnection,
        route: Option<&SavedTtsRoute>,
        loading: bool,
        busy: bool,
        speech_ctrl: &Entity<SpeechController>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let p = self.palette;
        let ctrl_read = speech_ctrl.read(cx);
        let st = self.speech_state.as_ref().expect("speech state");
        let fetch_error = ctrl_read.voice_error(conn);
        let cached = ctrl_read.voices_for_connection(conn);
        let availability =
            classify_connection_voice_availability(loading, fetch_error, cached, code);

        if !loading && ctrl_read.catalog_error(conn).is_some() {
            let id = conn.id.clone();
            controls_col = controls_col.child(
                div().flex().child(
                    mumo_button(
                        ("speech-reload-voices", index),
                        ButtonVariant::Outline,
                        ButtonSize::Sm,
                        &p,
                    )
                    .child(icon(I::ArrowsClockwise, 14.))
                    .text_label(ui_text!("settings.speech.language_voices.retry_catalogs"))
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.refresh_speech_catalogs(Some(&id), cx);
                    })),
                ),
            );
        }
        if let Some(route) = route
            && let Some(id) = route.voice_id.as_deref()
            && !loading
            && cached.is_none_or(|voices| !voices.iter().any(|v| v.id == id))
            && !st.manual_voice_inputs.contains_key(code)
        {
            let label = route.voice_label.as_deref().unwrap_or(id);
            let message = if cached.is_some() {
                ui_fmt!(
                    "settings.speech.language_voices.missing_voice",
                    voice = label
                )
            } else {
                ui_fmt!("settings.speech.language_voices.saved_voice", voice = label)
            };
            controls_col = controls_col.child(
                div()
                    .text_role(TextRole::Helper)
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(message),
            );
        }
        if cached.is_some() && availability == VoiceAvailability::NotInstalled {
            controls_col = controls_col.child(
                div()
                    .text_role(TextRole::Helper)
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(ui_text!(
                        "settings.speech.language_voices.voice_none_for_lang"
                    )),
            );
        }
        controls_col
    }
}

#[cfg(test)]
mod tests;
