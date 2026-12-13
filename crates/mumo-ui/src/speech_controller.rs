use std::{collections::HashMap, sync::Arc};

use gpui_kit::{Context, Entity, EventEmitter};
use mumo_core::{
    storage::{ProviderFile, SettingsFile},
    tts::{
        Connection, Engine, PlaybackEvent, Request, Service, Voice, tts_engines, tts_list_voices,
        tts_start, tts_stop,
    },
};
use serde_json::{Value, json};
use tokio::{runtime::Handle as TokioHandle, sync::mpsc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpeechPlaybackState {
    Loading,
    Playing,
    Sent,
    Error(String),
}

impl SpeechPlaybackState {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Loading | Self::Playing)
    }
}

#[derive(Clone, Debug)]
pub struct SpeechStatus {
    pub slot_id: String,
    pub state: SpeechPlaybackState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeechPreset {
    pub name: String,
    pub kind: String,
    pub url: Option<String>,
    pub model: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SpeechEngineMeta {
    pub kind: String,
    pub label: String,
    pub group: String,
    pub voice_mode: String,
    pub address: Option<String>,
    pub api_key_required: Option<bool>,
    pub api_key_missing_message: Option<String>,
    pub executable: bool,
    pub editor_controls: bool,
    pub sends_only: bool,
    pub always_show_label: bool,
    pub hint: Option<String>,
    pub presets: Vec<SpeechPreset>,
}

impl SpeechEngineMeta {
    pub fn from_json(value: &Value) -> Option<Self> {
        let kind = value["kind"].as_str()?.to_owned();
        let presets = value["presets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| {
                Some(SpeechPreset {
                    name: p["name"].as_str()?.to_owned(),
                    kind: kind.clone(),
                    url: p["url"].as_str().map(str::to_owned),
                    model: p["model"].as_str().map(str::to_owned),
                })
            })
            .collect();
        let api_key = value.get("apiKey").filter(|v| v.is_object());
        Some(Self {
            kind,
            label: value["label"].as_str().unwrap_or("").to_owned(),
            group: value["group"].as_str().unwrap_or("api").to_owned(),
            voice_mode: value["voice"].as_str().unwrap_or("list").to_owned(),
            address: value["address"].as_str().map(str::to_owned),
            api_key_required: api_key.and_then(|k| k["required"].as_bool()),
            api_key_missing_message: api_key
                .and_then(|k| k["missingMessage"].as_str())
                .map(str::to_owned),
            executable: value["executable"].as_bool().unwrap_or(false),
            editor_controls: value["editorControls"].as_bool().unwrap_or(false),
            sends_only: value["sendsOnly"].as_bool().unwrap_or(false),
            always_show_label: value["alwaysShowLabel"].as_bool().unwrap_or(false),
            hint: value["hint"].as_str().map(str::to_owned),
            presets,
        })
    }

    pub fn needs_voice_selection(&self) -> bool {
        self.voice_mode != "engine"
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedTtsConnection {
    pub gemini_models: Vec<(String, String)>,
    pub gemini_provider_id: Option<String>,
    pub id: String,
    pub name: String,
    pub kind: String,
    pub url: Option<String>,
    pub model: Option<String>,
    pub executable: Option<String>,
}

impl SavedTtsConnection {
    pub fn built_in_voices(&self) -> Option<&'static [Voice]> {
        static GEMINI: std::sync::LazyLock<Vec<Voice>> =
            std::sync::LazyLock::new(mumo_core::tts::gemini_voices);
        (self.kind == "gemini").then(|| GEMINI.as_slice())
    }

    pub(crate) fn from_provider(id: &str, provider: &ProviderFile) -> Option<Self> {
        let mut conn = Self::gemini_provider(id, &provider.name);
        let mut advertised = false;
        for (model, metadata) in provider
            .models
            .iter()
            .zip(crate::turn_config::classify_provider_models(provider))
        {
            let metadata = metadata.as_ref().unwrap_or(&model["modalities"]);
            let Some(id) = model["id"].as_str().filter(|id| !id.is_empty()) else {
                continue;
            };
            if metadata["speechSynthesis"] != true {
                continue;
            }
            advertised = true;
            if metadata["lifecycle"] == "retired"
                || provider
                    .extra
                    .get("disabledModelIds")
                    .and_then(Value::as_array)
                    .is_some_and(|ids| ids.iter().any(|value| value == id))
                || conn.gemini_models.iter().any(|(known, _)| known == id)
            {
                continue;
            }
            let name = model["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(id);
            conn.gemini_models.push((id.into(), name.into()));
        }
        if !advertised {
            conn.add_catalog_models();
        }
        conn.gemini_models
            .sort_by_key(|(id, _)| id != mumo_core::tts::DEFAULT_GEMINI_MODEL);
        conn.model = Some(conn.gemini_models.first()?.0.clone());
        Some(conn)
    }

    fn add_catalog_models(&mut self) {
        for id in mumo_core::byok::models::gemini_speech_models() {
            self.gemini_models.push((id.into(), id.into()));
        }
        if let Some(id) = &self.model
            && !self.gemini_models.iter().any(|(m, _)| m == id)
        {
            self.gemini_models.push((id.clone(), id.clone()));
        }
    }

    pub fn selected_model(&self, route: &SavedTtsRoute) -> Option<&str> {
        self.gemini_models
            .iter()
            .find(|(id, _)| Some(id) == route.model.as_ref())
            .map(|(id, _)| id.as_str())
            .or(self.model.as_deref())
    }

    fn gemini_provider(id: &str, name: &str) -> Self {
        SavedTtsConnection {
            id: format!("byok-{id}"),
            gemini_models: Vec::new(),
            gemini_provider_id: Some(id.to_owned()),
            name: ui_fmt!("settings.speech.gemini_provider", name = name),
            kind: "gemini".into(),
            url: None,
            model: None,
            executable: None,
        }
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            gemini_models: Vec::new(),
            gemini_provider_id: None,
            id: value["id"].as_str()?.to_owned(),
            name: value["name"].as_str()?.to_owned(),
            kind: value["kind"].as_str()?.to_owned(),
            url: value["url"].as_str().map(str::to_owned),
            model: value["model"].as_str().map(str::to_owned),
            executable: value["executable"].as_str().map(str::to_owned),
        })
    }

    pub fn to_json(&self) -> Value {
        let mut obj = json!({
            "id": self.id,
            "name": self.name,
            "kind": self.kind,
        });
        if let Some(url) = &self.url
            && !url.is_empty()
        {
            obj["url"] = Value::String(url.clone());
        }
        if let Some(model) = &self.model
            && !model.is_empty()
        {
            obj["model"] = Value::String(model.clone());
        }
        if let Some(executable) = &self.executable
            && !executable.is_empty()
        {
            obj["executable"] = Value::String(executable.clone());
        }
        obj
    }

    pub fn into_connection(&self) -> Option<Connection> {
        let kind: Engine = serde_json::from_value(Value::String(self.kind.clone())).ok()?;
        Some(Connection {
            id: self.id.clone(),
            name: self.name.clone(),
            kind,
            url: self.url.clone(),
            model: self.model.clone(),
            executable: self.executable.clone(),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedTtsRoute {
    pub connection_id: String,
    pub model: Option<String>,
    pub voice_id: Option<String>,
    pub voice_label: Option<String>,
}

impl SavedTtsRoute {
    pub fn from_json(value: &Value) -> Option<Self> {
        let connection_id = value["connectionId"].as_str()?.to_owned();
        Some(Self {
            connection_id,
            model: value["model"].as_str().map(str::to_owned),
            voice_id: value["voiceId"].as_str().map(str::to_owned),
            voice_label: value["voiceLabel"].as_str().map(str::to_owned),
        })
    }

    pub fn to_json(&self) -> Value {
        let mut obj = json!({ "connectionId": self.connection_id });
        if let Some(model) = &self.model {
            obj["model"] = Value::String(model.clone());
        }
        if let Some(id) = &self.voice_id
            && !id.is_empty()
        {
            obj["voiceId"] = Value::String(id.clone());
        }
        if let Some(label) = &self.voice_label
            && !label.is_empty()
        {
            obj["voiceLabel"] = Value::String(label.clone());
        }
        obj
    }
}

pub enum SpeechEvent {
    Updated,
    Error(String),
}

/// Manages active TTS playback (both Windows OS system voices and external engines),
/// voice lists per connection, and status updates on the UI thread.
pub struct SpeechController {
    service: Arc<Service>,
    runtime: TokioHandle,
    pub(crate) gemini_providers: Vec<SavedTtsConnection>,
    engines: Vec<SpeechEngineMeta>,
    system_voices: Vec<Voice>,
    connection_voices: HashMap<String, Vec<Voice>>,
    loading_voices: HashMap<String, bool>,
    voice_errors: HashMap<String, String>,
    current: Option<SpeechStatus>,
    generation: u64,
}

impl EventEmitter<SpeechEvent> for SpeechController {}

impl Drop for SpeechController {
    fn drop(&mut self) {
        if let Some(status) = self.current.take()
            && status.state.is_busy()
        {
            let service = self.service.clone();
            let id = status.slot_id;
            self.runtime.spawn_blocking(move || {
                let _ = tts_stop(&service, id);
            });
        }
    }
}

impl SpeechController {
    pub fn new(runtime: TokioHandle, cx: &mut Context<Self>) -> Self {
        let engines = serde_json::to_value(tts_engines())
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(SpeechEngineMeta::from_json)
            .collect();
        let controller = Self {
            service: Arc::new(Service::default()),
            runtime,
            gemini_providers: Vec::new(),
            engines,
            system_voices: Vec::new(),
            connection_voices: HashMap::new(),
            loading_voices: HashMap::new(),
            voice_errors: HashMap::new(),
            current: None,
            generation: 0,
        };
        controller.load_system_voices(cx);
        controller
    }

    pub fn connections(&self, settings: &SettingsFile) -> Vec<SavedTtsConnection> {
        let mut connections = load_connections(settings);
        for conn in &mut connections {
            if conn.kind == "gemini" {
                conn.add_catalog_models();
            }
        }
        connections.extend_from_slice(&self.gemini_providers);
        connections
    }

    pub fn engines(&self) -> &[SpeechEngineMeta] {
        &self.engines
    }

    pub fn engine_meta(&self, kind: &str) -> Option<&SpeechEngineMeta> {
        self.engines.iter().find(|entry| entry.kind == kind)
    }

    pub fn system_voices(&self) -> &[Voice] {
        &self.system_voices
    }

    pub fn voices_for_connection(&self, connection: &SavedTtsConnection) -> Option<&[Voice]> {
        connection.built_in_voices().or_else(|| {
            self.connection_voices
                .get(&connection.id)
                .map(Vec::as_slice)
        })
    }

    pub fn is_loading_voices(&self, connection_id: &str) -> bool {
        self.loading_voices
            .get(connection_id)
            .copied()
            .unwrap_or(false)
    }

    pub fn voice_error(&self, connection_id: &str) -> Option<&str> {
        self.voice_errors.get(connection_id).map(String::as_str)
    }

    pub fn status(&self, slot_id: &str) -> Option<&SpeechPlaybackState> {
        self.current
            .as_ref()
            .filter(|status| status.slot_id == slot_id)
            .map(|status| &status.state)
    }

    pub fn active_status(&self) -> Option<(&str, &SpeechPlaybackState)> {
        self.current
            .as_ref()
            .map(|status| (status.slot_id.as_str(), &status.state))
    }

    pub fn is_busy(&self, slot_id: &str) -> bool {
        self.status(slot_id)
            .is_some_and(SpeechPlaybackState::is_busy)
    }

    pub fn load_system_voices(&self, cx: &mut Context<Self>) {
        let runtime = self.runtime.clone();
        let connection = Connection {
            id: "system".into(),
            name: ui_text!("speech_controller.load_system_voices.voice").into(),
            kind: Engine::System,
            url: None,
            model: None,
            executable: None,
        };
        cx.spawn(async move |weak: gpui_kit::WeakEntity<Self>, cx| {
            let result = runtime
                .spawn(async move { tts_list_voices(connection).await })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            if let Ok(voices) = result {
                let _ = weak.update(cx, |this, cx| {
                    this.system_voices = voices;
                    cx.emit(SpeechEvent::Updated);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn fetch_voices(&mut self, connection: SavedTtsConnection, cx: &mut Context<Self>) {
        let id = connection.id.clone();
        let Some(parsed) = connection.into_connection() else {
            let error = ui_text!("speech_controller.fetch_voices.speech").to_owned();
            self.voice_errors.insert(id, error.clone());
            cx.emit(SpeechEvent::Error(error));
            cx.notify();
            return;
        };
        self.loading_voices.insert(id.clone(), true);
        self.voice_errors.remove(&id);
        cx.notify();

        let runtime = self.runtime.clone();
        cx.spawn(async move |weak: gpui_kit::WeakEntity<Self>, cx| {
            let result = runtime
                .spawn(async move { tts_list_voices(parsed).await })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                this.loading_voices.insert(id.clone(), false);
                match result {
                    Ok(voices) => {
                        this.voice_errors.remove(&id);
                        this.connection_voices.insert(id, voices);
                    }
                    Err(err) => {
                        this.voice_errors.insert(id, err.clone());
                        cx.emit(SpeechEvent::Error(err));
                    }
                }
                cx.emit(SpeechEvent::Updated);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn invalidate_voices(&mut self, connection_id: &str) {
        self.connection_voices.remove(connection_id);
        self.voice_errors.remove(connection_id);
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        let prev = self.current.take();
        if let Some(status) = prev {
            let service = self.service.clone();
            let runtime = self.runtime.clone();
            let slot = status.slot_id;
            runtime.spawn_blocking(move || {
                let _ = tts_stop(&service, slot);
            });
        }
        cx.emit(SpeechEvent::Updated);
        cx.notify();
    }

    pub fn stop_slot(&mut self, slot_id: &str, cx: &mut Context<Self>) {
        if self.current.as_ref().is_some_and(|s| s.slot_id == slot_id) {
            self.stop(cx);
        }
    }

    pub fn toggle_speak(
        &mut self,
        slot_id: impl Into<String>,
        text: impl Into<String>,
        lang_code: impl Into<String>,
        settings: &SettingsFile,
        cx: &mut Context<Self>,
    ) {
        let slot_id = slot_id.into();
        if self.is_busy(&slot_id) {
            self.stop(cx);
            return;
        }
        self.speak(slot_id, text, lang_code, settings, cx);
    }

    pub fn speak(
        &mut self,
        slot_id: impl Into<String>,
        text: impl Into<String>,
        lang_code: impl Into<String>,
        settings: &SettingsFile,
        cx: &mut Context<Self>,
    ) {
        let slot_id = slot_id.into();
        let text = text.into();
        let lang_code = lang_code.into();
        if text.trim().is_empty() {
            return;
        }
        if let Some(prev) = self.current.take()
            && prev.state.is_busy()
        {
            let service = self.service.clone();
            let prev_id = prev.slot_id;
            self.runtime.spawn_blocking(move || {
                let _ = tts_stop(&service, prev_id);
            });
        }

        let rate = settings
            .extra
            .get("ttsRate")
            .and_then(Value::as_f64)
            .unwrap_or(1.0) as f32;
        let connections = self.connections(settings);
        let routes = load_routes(settings);
        let os_voices = load_os_voices(settings);

        let route = routes.get(&lang_code);
        let resolved_external = route.and_then(|r| {
            let conn = connections.iter().find(|c| c.id == r.connection_id)?;
            let meta = self.engine_meta(&conn.kind);
            let mut parsed = conn.into_connection()?;
            if parsed.kind == Engine::Gemini {
                parsed.model = conn.selected_model(r).map(str::to_owned);
            }
            let voice_id = r.voice_id.as_deref().unwrap_or("").trim().to_owned();
            let needs_voice = meta.is_none_or(SpeechEngineMeta::needs_voice_selection);
            if needs_voice && voice_id.is_empty() {
                return None;
            }
            Some((parsed, voice_id, conn.gemini_provider_id.clone()))
        });

        let (connection, voice_id, gemini_provider_id) = match resolved_external {
            Some(pair) => pair,
            None => {
                let chosen = os_voices
                    .get(&lang_code)
                    .cloned()
                    .or_else(|| pick_os_voice(&self.system_voices, &lang_code))
                    .unwrap_or_default();
                (
                    Connection {
                        id: "system".into(),
                        name: ui_text!("speech_controller.load_system_voices.voice").into(),
                        kind: Engine::System,
                        url: None,
                        model: None,
                        executable: None,
                    },
                    chosen,
                    None,
                )
            }
        };

        self.generation = self.generation.wrapping_add(1);
        let play_gen = self.generation;
        self.current = Some(SpeechStatus {
            slot_id: slot_id.clone(),
            state: SpeechPlaybackState::Loading,
        });
        cx.emit(SpeechEvent::Updated);
        cx.notify();

        enum InternalEvent {
            Native(PlaybackEvent),
            Done,
            Failed(String),
        }

        let service = self.service.clone();
        let runtime = self.runtime.clone();
        let request = Request {
            gemini_provider_id,
            id: slot_id.clone(),
            connection,
            voice_id,
            text,
            language: lang_code,
            rate,
        };

        let (tx, mut rx) = mpsc::unbounded_channel::<InternalEvent>();
        let (raw_tx, mut raw_rx) = mpsc::unbounded_channel::<PlaybackEvent>();

        let forward_tx = tx.clone();
        runtime.spawn(async move {
            while let Some(ev) = raw_rx.recv().await {
                if forward_tx.send(InternalEvent::Native(ev)).is_err() {
                    break;
                }
            }
        });

        runtime.spawn(async move {
            let outcome = tts_start(&service, request, raw_tx).await;
            match outcome {
                Ok(()) => {
                    let _ = tx.send(InternalEvent::Done);
                }
                Err(err) => {
                    let _ = tx.send(InternalEvent::Failed(err));
                }
            }
        });

        cx.spawn(async move |weak: gpui_kit::WeakEntity<Self>, cx| {
            while let Some(event) = rx.recv().await {
                let keep_going = weak
                    .update(cx, |this, cx| {
                        if this.generation != play_gen {
                            return false;
                        }
                        match event {
                            InternalEvent::Native(native) => {
                                let label = serde_json::to_value(native)
                                    .ok()
                                    .and_then(|v| v["state"].as_str().map(str::to_owned))
                                    .unwrap_or_default();
                                match label.as_str() {
                                    "playing" => {
                                        this.current = Some(SpeechStatus {
                                            slot_id: slot_id.clone(),
                                            state: SpeechPlaybackState::Playing,
                                        });
                                    }
                                    "sent" => {
                                        this.current = Some(SpeechStatus {
                                            slot_id: slot_id.clone(),
                                            state: SpeechPlaybackState::Sent,
                                        });
                                    }
                                    _ => {}
                                }
                                cx.emit(SpeechEvent::Updated);
                                cx.notify();
                                true
                            }
                            InternalEvent::Failed(err) => {
                                this.current = Some(SpeechStatus {
                                    slot_id: slot_id.clone(),
                                    state: SpeechPlaybackState::Error(err.clone()),
                                });
                                cx.emit(SpeechEvent::Error(err));
                                cx.notify();
                                false
                            }
                            InternalEvent::Done => {
                                if !matches!(
                                    this.current.as_ref().map(|s| &s.state),
                                    Some(SpeechPlaybackState::Sent | SpeechPlaybackState::Error(_))
                                ) {
                                    this.current = None;
                                }
                                cx.emit(SpeechEvent::Updated);
                                cx.notify();
                                false
                            }
                        }
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }
}

pub fn load_connections(settings: &SettingsFile) -> Vec<SavedTtsConnection> {
    settings
        .extra
        .get("ttsConnections")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(SavedTtsConnection::from_json)
        .collect()
}

pub fn load_routes(settings: &SettingsFile) -> HashMap<String, SavedTtsRoute> {
    settings
        .extra
        .get("ttsRoutes")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| SavedTtsRoute::from_json(v).map(|r| (k.clone(), r)))
        .collect()
}

pub fn load_os_voices(settings: &SettingsFile) -> HashMap<String, String> {
    settings
        .extra
        .get("ttsVoices")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
        .collect()
}

pub fn load_extra_languages(settings: &SettingsFile) -> Vec<String> {
    settings
        .extra
        .get("ttsLanguages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

pub fn pick_os_voice(voices: &[Voice], lang_code: &str) -> Option<String> {
    let target = lang_code.trim().to_ascii_lowercase();
    let primary = target.split(['-', '_']).next().unwrap_or(&target);
    voices
        .iter()
        .find(|voice| {
            voice
                .language
                .as_deref()
                .is_some_and(|l| l.to_ascii_lowercase().starts_with(&target))
        })
        .or_else(|| {
            voices.iter().find(|voice| {
                voice
                    .language
                    .as_deref()
                    .is_some_and(|l| l.to_ascii_lowercase().starts_with(primary))
            })
        })
        .or_else(|| voices.first())
        .map(|voice| voice.id.clone())
}

#[allow(dead_code)]
fn _entity_check(_: &Entity<SpeechController>) {}

#[test]
fn gemini_route_survives_rename_and_manual_connections_never_inherit_keys() {
    let linked = SavedTtsConnection::gemini_provider("p1", "Original");
    let renamed = SavedTtsConnection::gemini_provider("p1", "Renamed");
    assert_eq!(linked.id, renamed.id);
    assert_ne!(linked.name, renamed.name);
    assert_eq!(linked.gemini_provider_id.as_deref(), Some("p1"));
    assert_eq!(linked.into_connection().unwrap().kind, Engine::Gemini);
    let manual = SavedTtsConnection::from_json(&linked.to_json()).unwrap();
    assert_eq!(manual.gemini_provider_id, None);
}

#[test]
fn gemini_voices_are_available_before_fetching() {
    let linked = SavedTtsConnection::gemini_provider("p1", "Gemini");
    let mut manual = SavedTtsConnection::from_json(&linked.to_json()).unwrap();
    for conn in [&linked, &manual] {
        let voices = conn.built_in_voices().unwrap();
        assert!(voices.iter().any(|voice| voice.id == "Kore"));
    }
    manual.kind = "voicevox".into();
    assert!(manual.built_in_voices().is_none());
}

#[test]
fn gemini_routes_keep_the_voice_and_resolve_enabled_speech_models() {
    let mut provider = ProviderFile::new(
        "p".into(),
        "Gemini".into(),
        "gemini".into(),
        "https://generativelanguage.googleapis.com".into(),
    );
    provider.models = vec![
        json!({"id":"gemini-3.8-flash-lite-tts", "name":"Lite"}),
        json!({"id":"gemini-3.8-flash-tts", "name":"Flash"}),
        json!({"id":"gemini-2.5-flash-preview-tts"}),
        json!({"id":"gemini-2.5-flash"}),
    ];
    provider.extra.insert(
        "disabledModelIds".into(),
        json!(["gemini-2.5-flash-preview-tts"]),
    );
    let conn = SavedTtsConnection::from_provider("p", &provider).unwrap();
    assert_eq!(conn.gemini_models.len(), 2);
    let mut route =
        SavedTtsRoute::from_json(&json!({"connectionId":conn.id, "voiceId":"Kore"})).unwrap();
    assert_eq!(
        conn.selected_model(&route),
        Some(mumo_core::tts::DEFAULT_GEMINI_MODEL)
    );
    route.model = Some("gemini-3.8-flash-lite-tts".into());
    let saved = SavedTtsRoute::from_json(&route.to_json()).unwrap();
    assert_eq!(saved, route);
    assert_eq!(
        conn.selected_model(&saved),
        Some("gemini-3.8-flash-lite-tts")
    );
}
