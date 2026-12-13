mod connections;
mod page;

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
    language::{LANGUAGES, find_language},
    storage::SettingsFile,
    tts::{
        self, Connection, Engine, Voice, tts_detect_executable, tts_has_key, tts_list_voices,
        tts_store_key, tts_validate_executable,
    },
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
        SavedTtsConnection, SavedTtsRoute, SpeechController, SpeechPlaybackState, SpeechPreset,
        load_connections, load_extra_languages, load_os_voices, load_routes,
    },
};

use crate::settings::{
    SettingsChange, SettingsView,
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
    let target = code.trim().to_ascii_lowercase();
    let primary = target.split(['-', '_']).next().unwrap_or(&target);
    voices
        .iter()
        .filter(|voice| match voice.language.as_deref() {
            None => true,
            Some(lang) => {
                let lower = lang.trim().to_ascii_lowercase().replace('_', "-");
                lower == target || lower.starts_with(&format!("{primary}-")) || lower == primary
            }
        })
        .collect()
}

fn validate_url(raw: &str, address_kind: &str) -> bool {
    let Ok(url) = tts_parse_url(raw) else {
        return false;
    };
    url.validate(address_kind)
}

struct ParsedAddr {
    scheme: String,
    host: String,
    has_port: bool,
    empty_path: bool,
    has_auth_or_query: bool,
}

impl ParsedAddr {
    fn validate(&self, address_kind: &str) -> bool {
        if self.has_auth_or_query {
            return false;
        }
        let is_local = matches!(
            self.host.as_str(),
            "127.0.0.1" | "localhost" | "::1" | "[::1]"
        );
        match address_kind {
            "tcp" => self.scheme == "tcp" && is_local && self.has_port && self.empty_path,
            "local-http" => self.scheme == "http" && is_local,
            _ => self.scheme == "https" || (self.scheme == "http" && is_local),
        }
    }
}

fn tts_parse_url(raw: &str) -> Result<ParsedAddr, ()> {
    let trimmed = raw.trim();
    let (scheme, rest) = trimmed.split_once("://").ok_or(())?;
    if scheme.is_empty() || rest.is_empty() || trimmed.contains('?') || trimmed.contains('#') {
        return Err(());
    }
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let path = &rest[authority_end..];
    if authority.contains('@') || authority.is_empty() {
        return Err(());
    }
    let (host, has_port) = if authority.starts_with('[') {
        let close = authority.find(']').ok_or(())?;
        let host = &authority[..=close];
        let after = &authority[close + 1..];
        let has_port = after
            .strip_prefix(':')
            .is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
        (host.to_ascii_lowercase(), has_port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        let has_port = !p.is_empty() && p.chars().all(|c| c.is_ascii_digit());
        if !has_port {
            return Err(());
        }
        (h.to_ascii_lowercase(), true)
    } else {
        (authority.to_ascii_lowercase(), false)
    };
    if host.is_empty() {
        return Err(());
    }
    Ok(ParsedAddr {
        scheme: scheme.to_ascii_lowercase(),
        host,
        has_port,
        empty_path: path.is_empty() || path == "/",
        has_auth_or_query: false,
    })
}

pub(in crate::settings) struct SpeechConnectionEditor {
    pub(in crate::settings) initial: SavedTtsConnection,
    pub(in crate::settings) existing: bool,
    pub(in crate::settings) name_input: Entity<InputState>,
    pub(in crate::settings) url_input: Entity<InputState>,
    pub(in crate::settings) model_input: Entity<InputState>,
    pub(in crate::settings) key_input: Entity<InputState>,
    pub(in crate::settings) executable: String,
    pub(in crate::settings) detected_path: Option<String>,
    pub(in crate::settings) detect_done: bool,
    pub(in crate::settings) key_saved: bool,
    pub(in crate::settings) forget_key: bool,
    pub(in crate::settings) confirm_delete: bool,
    pub(in crate::settings) saving: bool,
    pub(in crate::settings) scroll: ScrollHandle,
}

pub(in crate::settings) enum OsVoicesStatus {
    Loading,
    Loaded(Vec<Voice>),
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::settings) enum VoiceAvailability {
    Loading,
    FetchFailed,
    NotInstalled,
    Available,
}

pub(in crate::settings) fn classify_os_voice_availability(
    status: &OsVoicesStatus,
    fallback_system_voices: &[Voice],
    lang_code: &str,
) -> VoiceAvailability {
    match status {
        OsVoicesStatus::Loading => {
            if !voices_for_lang(fallback_system_voices, lang_code).is_empty() {
                VoiceAvailability::Available
            } else {
                VoiceAvailability::Loading
            }
        }
        OsVoicesStatus::Failed => VoiceAvailability::FetchFailed,
        OsVoicesStatus::Loaded(voices) => {
            if voices_for_lang(voices, lang_code).is_empty() {
                VoiceAvailability::NotInstalled
            } else {
                VoiceAvailability::Available
            }
        }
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
    row_engine_lists: HashMap<String, Entity<ListPopoverList>>,
    pub(in crate::settings) row_voice_lists: HashMap<String, Entity<ListPopoverList>>,
    pub(in crate::settings) manual_voice_inputs: HashMap<String, Entity<InputState>>,
    pub(in crate::settings) sample_inputs: HashMap<String, Entity<InputState>>,
    pub(in crate::settings) os_voices: OsVoicesStatus,
    pub(in crate::settings) editor: Option<SpeechConnectionEditor>,
    _subs: Vec<Subscription>,
}

impl SpeechState {
    pub(in crate::settings) fn new(window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let add_conn_list = cx.new(|cx| {
            ListPopoverList::new(ui_text!("settings.speech.new.label"), true, window, cx)
        });
        let add_lang_list = cx.new(|cx| {
            ListPopoverList::new(ui_text!("settings.speech.new.language"), true, window, cx)
        });
        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(
            &add_conn_list,
            window,
            |this, _, ev: &ListPopoverSelected, window, cx| {
                if let ListPopoverSelected::Item(preset_name) = ev {
                    this.speech_pick_preset(preset_name, window, cx);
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
            row_engine_lists: HashMap::new(),
            row_voice_lists: HashMap::new(),
            manual_voice_inputs: HashMap::new(),
            sample_inputs: HashMap::new(),
            os_voices: OsVoicesStatus::Loading,
            editor: None,
            _subs: subs,
        }
    }

    fn ensure_language_widgets(
        &mut self,
        code: &str,
        settings: &SettingsFile,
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
            self._subs.push(cx.subscribe_in(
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
            self._subs.push(sub);
        }
        if !self.manual_voice_inputs.contains_key(code) {
            let routes = load_routes(settings);
            let initial = routes
                .get(code)
                .and_then(|r| r.voice_id.clone())
                .unwrap_or_default();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(ui_text!(
                        "settings.speech.ensure_language_widgets.voice_input"
                    ))
                    .default_value(initial)
            });
            let code_owned = code.to_owned();
            let sub = cx.subscribe_in(
                &input,
                window,
                move |this, state, ev: &InputEvent, _, cx| {
                    if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        let voice_id = state.read(cx).value().trim().to_owned();
                        this.speech_set_manual_voice(&code_owned, &voice_id, cx);
                    }
                },
            );
            self.manual_voice_inputs.insert(code.to_owned(), input);
            self._subs.push(sub);
        }
        if sample_text(code).is_empty() && !self.sample_inputs.contains_key(code) {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(ui_text!("settings.speech.sample_text_placeholder"))
            });
            self.sample_inputs.insert(code.to_owned(), input);
        }
    }
}

impl SettingsView {
    pub(in crate::settings) fn speech_set_row_engine(
        &mut self,
        lang_code: &str,
        connection_id: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(ctrl) = &self.speech {
            ctrl.update(cx, |c, cx| c.stop_slot(&format!("test-{lang_code}"), cx));
        }
        let code = lang_code.to_owned();
        let (id, model) = connection_id
            .split_once(':')
            .map_or((connection_id, None), |(id, model)| {
                (id, Some(model.to_owned()))
            });
        let chosen = id.to_owned();
        self.change(
            SettingsChange::Speech,
            move |settings| {
                let mut routes = load_routes(settings);
                if chosen == "__os__" || chosen.is_empty() {
                    routes.remove(&code);
                } else {
                    let route = routes.entry(code).or_default();
                    if route.connection_id != chosen {
                        *route = SavedTtsRoute {
                            connection_id: chosen,
                            ..Default::default()
                        };
                    }
                    route.model = model;
                }
                let routes_obj: serde_json::Map<String, Value> =
                    routes.into_iter().map(|(k, v)| (k, v.to_json())).collect();
                settings
                    .extra
                    .insert("ttsRoutes".into(), Value::Object(routes_obj));
            },
            cx,
        );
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
                .find(|conn| conn.id == route.connection_id)
        {
            let mut updated = route.clone();
            let voice_label = speech
                .read(cx)
                .voices_for_connection(&conn)
                .and_then(|vs| vs.iter().find(|v| v.id == chosen).map(|v| v.label.clone()));
            self.change(
                SettingsChange::Speech,
                move |settings| {
                    let mut routes = load_routes(settings);
                    updated.voice_id = Some(chosen);
                    updated.voice_label = voice_label;
                    routes.insert(code, updated);
                    let obj: serde_json::Map<String, Value> =
                        routes.into_iter().map(|(k, v)| (k, v.to_json())).collect();
                    settings
                        .extra
                        .insert("ttsRoutes".into(), Value::Object(obj));
                },
                cx,
            );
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
                if let Some(existing) = routes.get_mut(&code) {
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
        let code = code.to_owned();
        self.change(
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
    }

    pub(in crate::settings) fn refresh_os_voices(
        &mut self,
        notify_error: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(st) = &mut self.speech_state {
            st.os_voices = OsVoicesStatus::Loading;
        }
        if let Some(ctrl) = &self.speech {
            ctrl.update(cx, |c, cx| c.load_system_voices(cx));
        }
        cx.notify();

        let connection = Connection {
            id: "system".into(),
            name: ui_text!("speech_controller.load_system_voices.voice").into(),
            kind: Engine::System,
            url: None,
            model: None,
            executable: None,
        };
        let task = self
            .runtime
            .spawn(async move { tts_list_voices(connection).await });
        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                if let Some(st) = &mut this.speech_state {
                    match result {
                        Ok(voices) => {
                            st.os_voices = OsVoicesStatus::Loaded(voices);
                        }
                        Err(err) => {
                            st.os_voices = OsVoicesStatus::Failed;
                            if notify_error {
                                this.error(err, cx);
                            }
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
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
mod tests {
    use super::*;

    fn voice(id: &str, lang: &str) -> Voice {
        Voice {
            id: id.into(),
            label: id.into(),
            language: Some(lang.into()),
        }
    }

    #[test]
    fn speech_distinguishes_os_voice_fetch_error_from_not_installed() {
        let failed = OsVoicesStatus::Failed;
        assert_eq!(
            classify_os_voice_availability(&failed, &[], "ja"),
            VoiceAvailability::FetchFailed
        );

        let loaded_only_en = OsVoicesStatus::Loaded(vec![voice("en-1", "en-US")]);
        assert_eq!(
            classify_os_voice_availability(&loaded_only_en, &[], "ja"),
            VoiceAvailability::NotInstalled
        );
        assert_eq!(
            classify_os_voice_availability(&loaded_only_en, &[], "en"),
            VoiceAvailability::Available
        );

        let loading = OsVoicesStatus::Loading;
        assert_eq!(
            classify_os_voice_availability(&loading, &[], "ja"),
            VoiceAvailability::Loading
        );
        // Existing controller voices allow immediate OS voice audition while refreshing.
        let cached = vec![voice("ja-1", "ja-JP")];
        assert_eq!(
            classify_os_voice_availability(&loading, &cached, "ja"),
            VoiceAvailability::Available
        );
    }

    #[test]
    fn speech_distinguishes_remote_voice_fetch_error_from_not_installed() {
        assert_eq!(
            classify_connection_voice_availability(true, None, None, "ja"),
            VoiceAvailability::Loading
        );
        assert_eq!(
            classify_connection_voice_availability(false, Some("connection refused"), None, "ja"),
            VoiceAvailability::FetchFailed
        );
        let en_only = vec![voice("en-1", "en-US")];
        assert_eq!(
            classify_connection_voice_availability(false, None, Some(&en_only), "ja"),
            VoiceAvailability::NotInstalled
        );
        assert_eq!(
            classify_connection_voice_availability(false, None, Some(&en_only), "en"),
            VoiceAvailability::Available
        );
    }
}
