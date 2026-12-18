mod connections;
mod page;

use crate::components::input::InputLabelExt as _;
use std::collections::{HashMap, HashSet};

use gpui_kit::{
    Anchor, AnyElement, AppContext as _, Context, Entity, Focusable as _, FontWeight, IntoElement,
    ParentElement, ScrollHandle, SharedString, Styled, Subscription, Window,
    base::input::{Input, InputEvent, InputState},
    div, img,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    language::LANGUAGES,
    storage::SettingsFile,
    tts::{Address, Engine, EngineSettings, ModelChoice, Voice, tts_has_key, tts_store_key},
};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    assets::{PhosphorIcon as I, flag_image, icon},
    components::{
        ButtonSize, ButtonVariant, ListPopoverList, ListPopoverSelected, PopoverItem, SelectOption,
        SelectSize, list_popover, mumo_button, mumo_icon_button, mumo_select, with_tooltip,
    },
    speech_controller::{
        OsVoicesStatus, SavedTtsConnection, SavedTtsRoute, SpeechController, SpeechPreset,
        allows_voice_input, load_connections, load_extra_languages, load_os_voices, load_routes,
        speech_error_message,
    },
};

use crate::settings::{
    SettingsChange, SettingsSection, SettingsView,
    parts::{
        back_button, empty_note, field_label, group_row, group_surface, input_shell, row_copy,
        section_heading, settings_group, settings_subpage,
    },
};

const RATES: [(&str, f64); 4] = [("0.8×", 0.8), ("1.0×", 1.0), ("1.2×", 1.2), ("1.5×", 1.5)];

const DEFAULT_LANG_CODES: [&str; 5] = ["ja", "en", "zh-Hans", "zh-Hant", "ko"];

fn sample_text(code: &str) -> &'static str {
    match code {
        "ja" => "これは読み上げのテストです。",
        "en" => "This is a speech playback test.",
        "zh-Hans" => "这是语音朗读测试。",
        "zh-Hant" => "這是語音朗讀測試。",
        "ko" => "음성 읽기 테스트입니다.",
        _ => "",
    }
}

fn rate_index(rate: f64) -> usize {
    RATES
        .iter()
        .enumerate()
        .min_by(|(_, (_, a)), (_, (_, b))| {
            (a - rate)
                .abs()
                .partial_cmp(&(b - rate).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map_or(1, |(idx, _)| idx)
}

fn voice_select_slot() -> gpui_kit::Div {
    div().min_w_0().flex_basis(px(192.)).flex_grow_1()
}

fn find_lang_by_code(code: &str) -> Option<&'static mumo_core::language::Language> {
    LANGUAGES.iter().find(|l| l.code.eq_ignore_ascii_case(code))
}

fn voices_for_lang<'a>(voices: &'a [Voice], code: &str) -> Vec<&'a Voice> {
    let mut matches: Vec<_> = voices
        .iter()
        .filter(|voice| crate::speech_controller::voice_matches(voice, code))
        .collect();
    matches.sort_by_cached_key(|voice| voice.label.to_lowercase());
    matches
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::settings) enum SpeechDeletion {
    Connection,
    Key,
}

pub(in crate::settings) struct SpeechConnectionEditor {
    pub(in crate::settings) initial: SavedTtsConnection,
    pub(in crate::settings) existing: bool,
    pub(in crate::settings) name_input: Entity<InputState>,
    pub(in crate::settings) url_input: Entity<InputState>,
    pub(in crate::settings) model_input: Entity<InputState>,
    pub(in crate::settings) key_input: crate::components::SecretInput,
    pub(in crate::settings) key_saved: bool,
    original_key: Option<String>,
    pub(in crate::settings) confirm_delete: Option<SpeechDeletion>,
    pub(in crate::settings) saving: bool,
    pub(in crate::settings) scroll: ScrollHandle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::settings) enum VoiceAvailability {
    Loading,
    FetchFailed,
    NotInstalled,
    Available,
}

fn classify_os_voice_availability(
    status: OsVoicesStatus,
    has_matching_voice: bool,
) -> VoiceAvailability {
    match status {
        OsVoicesStatus::Failed => VoiceAvailability::FetchFailed,
        _ if has_matching_voice => VoiceAvailability::Available,
        OsVoicesStatus::Loading => VoiceAvailability::Loading,
        OsVoicesStatus::Loaded => VoiceAvailability::NotInstalled,
    }
}

pub(in crate::settings) fn classify_connection_voice_availability(
    loading: bool,
    fetch_error: Option<&str>,
    cached_voices: Option<&[Voice]>,
    lang_code: &str,
) -> VoiceAvailability {
    if loading {
        VoiceAvailability::Loading
    } else if fetch_error.is_some() {
        VoiceAvailability::FetchFailed
    } else if let Some(voices) = cached_voices {
        if voices_for_lang(voices, lang_code).is_empty() {
            VoiceAvailability::NotInstalled
        } else {
            VoiceAvailability::Available
        }
    } else {
        VoiceAvailability::NotInstalled
    }
}

pub(in crate::settings) struct SpeechState {
    pub(in crate::settings) add_conn_list: Entity<ListPopoverList>,
    pub(in crate::settings) add_lang_list: Entity<ListPopoverList>,
    engine_list_locale: &'static str,
    row_engine_lists: HashMap<String, Entity<ListPopoverList>>,
    pub(in crate::settings) row_voice_lists: HashMap<String, Entity<ListPopoverList>>,
    pub(in crate::settings) manual_voice_inputs: HashMap<String, Entity<InputState>>,
    pub(in crate::settings) sample_inputs: HashMap<String, Entity<InputState>>,
    pub(in crate::settings) editor: Option<SpeechConnectionEditor>,
    _subs: Vec<Subscription>,
    language_subs: HashMap<String, Vec<Subscription>>,
}

impl SpeechState {
    pub(in crate::settings) fn new(window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let add_conn_list = cx.new(|cx| {
            ListPopoverList::new(ui_text!("settings.speech.fields.engine"), true, window, cx)
        });
        let add_lang_list = cx.new(|cx| {
            ListPopoverList::new(
                ui_text!("settings.speech.fields.language"),
                true,
                window,
                cx,
            )
        });
        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(
            &add_conn_list,
            window,
            |this, _, ev: &ListPopoverSelected, window, cx| {
                if let ListPopoverSelected::Item(preset_id) = ev {
                    this.speech_pick_preset(preset_id, window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &add_lang_list,
            window,
            |this, _, ev: &ListPopoverSelected, _, cx| {
                if let ListPopoverSelected::Item(code) = ev {
                    this.speech_add_language(code, cx);
                }
            },
        ));
        Self {
            add_conn_list,
            add_lang_list,
            engine_list_locale: crate::i18n::current_locale_id(),
            row_engine_lists: HashMap::new(),
            row_voice_lists: HashMap::new(),
            manual_voice_inputs: HashMap::new(),
            sample_inputs: HashMap::new(),
            editor: None,
            _subs: subs,
            language_subs: HashMap::new(),
        }
    }

    fn retain_languages(&mut self, visible: &HashSet<&str>) {
        self.row_engine_lists
            .retain(|id, _| visible.contains(id.as_str()));
        self.row_voice_lists
            .retain(|id, _| visible.contains(id.as_str()));
        self.manual_voice_inputs
            .retain(|id, _| visible.contains(id.as_str()));
        self.sample_inputs
            .retain(|id, _| visible.contains(id.as_str()));
        self.language_subs
            .retain(|id, _| visible.contains(id.as_str()));
    }

    fn ensure_language_widgets(
        &mut self,
        code: &str,
        manual_route: Option<&SavedTtsRoute>,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) {
        if !self.row_engine_lists.contains_key(code) {
            let list = cx.new(|cx| {
                let mut list =
                    ListPopoverList::new(ui_text!("settings.models.model"), true, window, cx);
                list.match_trigger_width();
                list
            });
            let language = code.to_owned();
            self.language_subs
                .entry(code.to_owned())
                .or_default()
                .push(cx.subscribe_in(
                    &list,
                    window,
                    move |this, _, ev: &ListPopoverSelected, _, cx| {
                        if let ListPopoverSelected::Item(id) = ev {
                            this.speech_set_row_engine(&language, id, cx);
                        }
                    },
                ));
            self.row_engine_lists.insert(code.to_owned(), list);
        }
        if !self.row_voice_lists.contains_key(code) {
            let list = cx.new(|cx| {
                let mut list =
                    ListPopoverList::new(ui_text!("settings.speech.voice"), true, window, cx);
                list.match_trigger_width();
                list
            });
            let code_owned = code.to_owned();
            let sub = cx.subscribe_in(
                &list,
                window,
                move |this, _, ev: &ListPopoverSelected, _, cx| {
                    if let ListPopoverSelected::Item(voice_id) = ev {
                        this.speech_set_row_voice(&code_owned, voice_id, cx);
                    }
                },
            );
            self.row_voice_lists.insert(code.to_owned(), list);
            self.language_subs
                .entry(code.to_owned())
                .or_default()
                .push(sub);
        }
        if manual_route.is_none() {
            self.manual_voice_inputs.remove(code);
        }
        if let Some(route) = manual_route
            && !self.manual_voice_inputs.contains_key(code)
        {
            let initial = route.voice_id.clone().unwrap_or_default();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .input_label(ui_text!("settings.speech.fields.voice_id_placeholder"))
                    .placeholder(ui_text!("settings.speech.fields.voice_id_placeholder"))
                    .default_value(initial)
            });
            let code_owned = code.to_owned();
            cx.subscribe_in(
                &input,
                window,
                move |this, state, ev: &InputEvent, _, cx| {
                    if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. })
                        && !state.read(cx).is_composing()
                        && this
                            .speech_state
                            .as_ref()
                            .and_then(|st| st.manual_voice_inputs.get(&code_owned))
                            == Some(state)
                    {
                        let voice_id = state.read(cx).value().trim().to_owned();
                        this.speech_set_manual_voice(&code_owned, &voice_id, cx);
                    }
                },
            )
            .detach();
            self.manual_voice_inputs.insert(code.to_owned(), input);
        }
        if sample_text(code).is_empty() && !self.sample_inputs.contains_key(code) {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .input_label(ui_text!("settings.speech.sample_text_placeholder"))
                    .placeholder(ui_text!("settings.speech.sample_text_placeholder"))
            });
            self.sample_inputs.insert(code.to_owned(), input);
        }
    }
}

fn selected_route(
    conn: &SavedTtsConnection,
    model: Option<&str>,
    previous: Option<&SavedTtsRoute>,
) -> Option<SavedTtsRoute> {
    let valid = match model {
        Some(id) => conn.models.iter().any(|choice| choice.id == id),
        None => conn.models.is_empty() || conn.offers_provider_default(),
    };
    if !valid {
        return None;
    }
    let mut route = previous
        .filter(|route| route.connection_id == conn.id)
        .cloned()
        .unwrap_or_else(|| SavedTtsRoute {
            connection_id: conn.id.clone(),
            ..Default::default()
        });
    // A bare row before discovery is not an explicit request to change a saved model.
    if model.is_some() || !conn.supports_model_discovery() || !conn.models.is_empty() {
        route.model = model.map(str::to_owned);
    }
    Some(route)
}

fn assigned_connections<'a>(
    settings: &SettingsFile,
    connections: &'a [SavedTtsConnection],
) -> Vec<&'a SavedTtsConnection> {
    let extra = load_extra_languages(settings);
    let routes = load_routes(settings);
    connections
        .iter()
        .filter(|conn| {
            routes.iter().any(|(code, route)| {
                route.connection_id == conn.id
                    && (DEFAULT_LANG_CODES.contains(&code.as_str()) || extra.contains(code))
                    && conn.supports_language(code)
            })
        })
        .collect()
}

fn catalog_targets<'a>(
    settings: &SettingsFile,
    connections: &'a [SavedTtsConnection],
    only: Option<&str>,
) -> Vec<(&'a SavedTtsConnection, bool)> {
    let assigned = assigned_connections(settings, connections);
    connections
        .iter()
        .filter(|conn| only.is_none_or(|id| conn.id == id))
        .filter_map(|conn| {
            let with_voices = assigned.contains(&conn);
            // Load discoverable models even before a language is assigned.
            (with_voices || conn.supports_model_discovery()).then_some((conn, with_voices))
        })
        .collect()
}

impl SettingsView {
    pub(in crate::settings) fn refresh_speech_catalogs(
        &self,
        only: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(speech) = &self.speech else { return };
        if !self.opened || self.active != SettingsSection::Speech {
            return;
        }
        let settings = self.store.snapshot();
        let connections = speech.read(cx).connections(&settings);
        for (conn, with_voices) in catalog_targets(&settings, &connections, only) {
            speech.update(cx, |ctrl, cx| ctrl.fetch_catalogs(conn, with_voices, cx));
        }
        cx.notify();
    }

    pub(in crate::settings) fn speech_catalog_updated(
        &mut self,
        id: &str,
        prefetch: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.opened
            || self.active != SettingsSection::Speech
            || self
                .speech_state
                .as_ref()
                .is_some_and(|state| state.editor.is_some())
        {
            return;
        }
        let settings = self.store.snapshot();
        let Some(speech) = &self.speech else { return };
        let connections = speech.read(cx).connections(&settings);
        let Some(conn) = connections.iter().find(|conn| conn.id == id) else {
            return;
        };
        if !prefetch && !assigned_connections(&settings, &connections).contains(&conn) {
            return;
        }
        if !speech.read(cx).is_loading_voices(conn)
            && let Some(error) = speech.read(cx).catalog_error(conn).map(str::to_owned)
        {
            self.error(error, cx);
        }
        cx.notify();
    }

    pub(in crate::settings) fn speech_set_row_engine(
        &mut self,
        lang_code: &str,
        selection: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(ctrl) = &self.speech else { return };
        let settings = self.store.snapshot();
        let (id, model) = selection
            .split_once(':')
            .map_or((selection, None), |(id, model)| (id, Some(model)));
        let chosen = if id == "__os__" {
            None
        } else {
            let connections = ctrl.read(cx).connections(&settings);
            let Some(conn) = connections
                .iter()
                .find(|conn| conn.id == id && conn.supports_language(lang_code))
            else {
                return;
            };
            let Some(route) = selected_route(conn, model, load_routes(&settings).get(lang_code))
            else {
                return;
            };
            Some(route)
        };
        ctrl.update(cx, |c, cx| c.stop_slot(&format!("test-{lang_code}"), cx));
        let code = lang_code.to_owned();
        let saved = self.change(
            SettingsChange::Speech,
            move |settings| {
                let mut routes = load_routes(settings);
                if let Some(route) = chosen {
                    routes.insert(code, route);
                } else {
                    routes.remove(&code);
                }
                let routes_obj: serde_json::Map<String, Value> =
                    routes.into_iter().map(|(k, v)| (k, v.to_json())).collect();
                settings
                    .extra
                    .insert("ttsRoutes".into(), Value::Object(routes_obj));
            },
            cx,
        );
        if saved {
            if let Some(st) = &mut self.speech_state {
                st.manual_voice_inputs.remove(lang_code);
            }
            self.refresh_speech_catalogs(Some(id), cx);
        }
    }

    pub(in crate::settings) fn speech_set_row_voice(
        &mut self,
        lang_code: &str,
        voice_id: &str,
        cx: &mut Context<Self>,
    ) {
        let code = lang_code.to_owned();
        let chosen = voice_id.to_owned();
        let settings = self.store.snapshot();
        let routes = load_routes(&settings);
        if let Some(route) = routes.get(&code)
            && let Some(speech) = &self.speech
            && let Some(conn) = speech
                .read(cx)
                .connections(&settings)
                .into_iter()
                .find(|conn| conn.id == route.connection_id && conn.supports_language(lang_code))
        {
            let mut updated = route.clone();
            let Some(voice_label) = speech
                .read(cx)
                .voices_for_connection(&conn)
                .and_then(|vs| {
                    vs.iter().find(|v| {
                        v.id == chosen && crate::speech_controller::voice_matches(v, lang_code)
                    })
                })
                .map(|voice| voice.label.clone())
            else {
                return;
            };
            let saved = self.change(
                SettingsChange::Speech,
                move |settings| {
                    let mut routes = load_routes(settings);
                    updated.voice_id = Some(chosen);
                    updated.voice_label = Some(voice_label);
                    routes.insert(code, updated);
                    let obj: serde_json::Map<String, Value> =
                        routes.into_iter().map(|(k, v)| (k, v.to_json())).collect();
                    settings
                        .extra
                        .insert("ttsRoutes".into(), Value::Object(obj));
                },
                cx,
            );
            if saved && let Some(st) = &mut self.speech_state {
                st.manual_voice_inputs.remove(lang_code);
            }
        } else {
            self.change(
                SettingsChange::Speech,
                move |settings| {
                    let mut voices = load_os_voices(settings);
                    if chosen == "__os_default__" || chosen.is_empty() {
                        voices.remove(&code);
                    } else {
                        voices.insert(code, chosen);
                    }
                    let obj: serde_json::Map<String, Value> = voices
                        .into_iter()
                        .map(|(k, v)| (k, Value::String(v)))
                        .collect();
                    settings
                        .extra
                        .insert("ttsVoices".into(), Value::Object(obj));
                },
                cx,
            );
        }
    }

    pub(in crate::settings) fn speech_set_manual_voice(
        &mut self,
        lang_code: &str,
        voice_id: &str,
        cx: &mut Context<Self>,
    ) {
        let code = lang_code.to_owned();
        let trimmed = voice_id.trim().to_owned();
        self.change(
            SettingsChange::Speech,
            move |settings| {
                let mut routes = load_routes(settings);
                if let Some(existing) = routes.get_mut(&code)
                    && existing.voice_id.as_deref().unwrap_or_default() != trimmed
                {
                    existing.voice_id = (!trimmed.is_empty()).then_some(trimmed);
                    existing.voice_label = None;
                }
                let obj: serde_json::Map<String, Value> =
                    routes.into_iter().map(|(k, v)| (k, v.to_json())).collect();
                settings
                    .extra
                    .insert("ttsRoutes".into(), Value::Object(obj));
            },
            cx,
        );
    }

    pub(in crate::settings) fn speech_add_language(&mut self, code: &str, cx: &mut Context<Self>) {
        let restored = load_routes(&self.store.snapshot()).remove(code);
        let code = code.to_owned();
        let saved = self.change(
            SettingsChange::Speech,
            move |settings| {
                let mut extra = load_extra_languages(settings);
                if !DEFAULT_LANG_CODES.contains(&code.as_str()) && !extra.iter().any(|c| c == &code)
                {
                    extra.push(code);
                    settings.extra.insert(
                        "ttsLanguages".into(),
                        Value::Array(extra.into_iter().map(Value::String).collect()),
                    );
                }
            },
            cx,
        );
        if saved && let Some(route) = restored {
            self.refresh_speech_catalogs(Some(&route.connection_id), cx);
        }
    }

    pub(in crate::settings) fn refresh_os_voices(&mut self, cx: &mut Context<Self>) {
        if let Some(ctrl) = &self.speech {
            ctrl.update(cx, |ctrl, cx| ctrl.load_system_voices(cx));
            cx.notify();
        }
    }

    pub(in crate::settings) fn speech_remove_language(
        &mut self,
        code: &str,
        cx: &mut Context<Self>,
    ) {
        let code = code.to_owned();
        self.change(
            SettingsChange::Speech,
            move |settings| {
                let extra: Vec<Value> = load_extra_languages(settings)
                    .into_iter()
                    .filter(|c| c != &code)
                    .map(Value::String)
                    .collect();
                settings
                    .extra
                    .insert("ttsLanguages".into(), Value::Array(extra));
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests;
