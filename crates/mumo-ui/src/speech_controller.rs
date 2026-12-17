use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use gpui_kit::{Context, Entity, EventEmitter};
use mumo_core::{
    storage::{ProviderFile, SettingsFile},
    tts::{
        self, Connection, Engine, ModelChoice, PlaybackEvent, Request, Service, TtsModel, Voice,
        tts_engines, tts_list_voices, tts_start, tts_stop,
    },
};
use serde_json::{Value, json};
use tokio::{runtime::Handle as TokioHandle, sync::mpsc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpeechPlaybackState {
    Loading,
    Playing,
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

/// A view of a static engine preset, with the engine kept alongside its settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SpeechPreset {
    pub name: &'static str,
    pub kind: Engine,
    pub url: Option<&'static str>,
    pub model: Option<&'static str>,
}

impl SpeechPreset {
    pub fn id(&self) -> &'static str {
        self.url.unwrap_or_else(|| self.kind.id())
    }
}

pub(crate) fn allows_voice_input(
    settings: &tts::EngineSettings,
    failed: bool,
    cached: Option<&[Voice]>,
) -> bool {
    settings.voice == tts::VoiceChoice::Manual
        || (settings.manual_voice_fallback && failed && cached.is_none_or(<[Voice]>::is_empty))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedTtsConnection {
    pub preset_id: Option<String>,
    /// Runtime choices only: settings persist a connection default and per-language overrides.
    pub models: Vec<TtsModel>,
    pub gemini_provider_id: Option<String>,
    pub id: String,
    pub name: String,
    pub kind: String,
    pub url: Option<String>,
    pub model: Option<String>,
    pub executable: Option<String>,
}

impl SavedTtsConnection {
    pub(crate) fn supports_language(&self, code: &str) -> bool {
        self.engine()
            .is_none_or(|kind| kind.supports_language(code))
    }

    pub(crate) fn supports_model_discovery(&self) -> bool {
        self.engine().is_some_and(Engine::supports_model_discovery)
    }

    pub(crate) fn offers_provider_default(&self) -> bool {
        self.model.as_ref().is_none_or(|id| id.trim().is_empty())
            && self.engine().is_some_and(|kind| {
                kind.supports_model_discovery() && kind.model_choice() == ModelChoice::Optional
            })
    }

    pub fn built_in_voices(&self) -> Option<&'static [Voice]> {
        self.engine()?.built_in_voices()
    }

    pub(crate) fn from_provider(id: &str, provider: &ProviderFile) -> Option<Self> {
        // TTS always sends the provider key and text to Google's Interactions API.
        let official = mumo_core::byok::types::ProviderKind::Gemini
            .spec()
            .default_base_url;
        let base = provider.base_url.trim().trim_end_matches('/');
        if !base.is_empty() && base != official && Some(base) != official.strip_suffix("/v1beta") {
            return None;
        }
        let mut conn = Self::gemini_provider(id, &provider.name);
        let mut advertised = false;
        for (model, metadata) in provider
            .models
            .iter()
            .zip(crate::turn_config::classify_provider_models(provider))
        {
            let Some(metadata) = metadata.as_deref().or_else(|| model.modalities()) else {
                continue;
            };
            let Some(id) = model.id().filter(|id| !id.is_empty()) else {
                continue;
            };
            if !metadata.speech_synthesis() {
                continue;
            }
            advertised = true;
            if metadata.lifecycle() == Some("retired")
                || conn.models.iter().any(|known| known.id == id)
            {
                continue;
            }
            let name = model.name().filter(|s| !s.is_empty()).unwrap_or(id);
            conn.models.push(TtsModel {
                id: id.into(),
                name: name.into(),
            });
        }
        if !advertised {
            conn.models = Engine::Gemini.known_models();
        }
        let disabled: HashSet<&str> = provider.disabled_model_ids().collect();
        conn.models
            .retain(|model| !disabled.contains(model.id.as_str()));
        conn.models
            .sort_by_key(|model| model.id != tts::DEFAULT_GEMINI_MODEL);
        conn.model = Some(conn.models.first()?.id.clone());
        Some(conn)
    }

    fn populate_models(&mut self, discovered: &[TtsModel]) {
        let Some(kind) = self.engine() else { return };
        if kind.supports_model_discovery() {
            self.models = discovered.to_vec();
            return;
        }
        self.models = kind.known_models();
        if !self.models.is_empty()
            && let Some(id) = self.model.as_ref().filter(|id| !id.trim().is_empty())
            && !self.models.iter().any(|model| model.id == *id)
        {
            self.models.push(TtsModel {
                id: id.clone(),
                name: id.clone(),
            });
        }
    }

    pub fn selected_model<'a>(&'a self, route: &'a SavedTtsRoute) -> Option<&'a str> {
        // A saved model remains usable before discovery or if the catalog fails.
        // Linked Gemini providers must never re-enable a disabled model via a stale route.
        route
            .model
            .as_deref()
            .filter(|id| {
                !id.trim().is_empty()
                    && (self.supports_model_discovery() || !self.models.is_empty())
            })
            .filter(|id| {
                self.gemini_provider_id.is_none() || self.models.iter().any(|model| model.id == *id)
            })
            .or(self.model.as_deref().filter(|id| !id.trim().is_empty()))
    }

    fn for_route(&self, route: &SavedTtsRoute) -> Option<Connection> {
        let mut connection = self.into_connection()?;
        connection.model = self.selected_model(route).map(str::to_owned);
        Some(connection)
    }

    fn gemini_provider(id: &str, name: &str) -> Self {
        SavedTtsConnection {
            id: format!("byok-{id}"),
            preset_id: None,
            models: Vec::new(),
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
            models: Vec::new(),
            gemini_provider_id: None,
            preset_id: value["presetId"].as_str().map(str::to_owned),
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
        if let Some(id) = &self.preset_id {
            obj["presetId"] = Value::String(id.clone());
        }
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

    fn engine(&self) -> Option<Engine> {
        Engine::from_id(&self.kind)
    }

    pub fn into_connection(&self) -> Option<Connection> {
        let kind = self.engine()?;
        Some(Connection {
            id: self.id.clone(),
            name: self.name.clone(),
            kind,
            url: self.url.clone(),
            model: self.model.clone(),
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

pub struct SpeechControls {
    pub active: Option<SpeechStatus>,
    pub languages: HashSet<&'static str>,
}

impl SpeechControls {
    pub fn status(&self, slot: &str) -> Option<&SpeechPlaybackState> {
        self.active
            .as_ref()
            .filter(|s| s.slot_id == slot)
            .map(|s| &s.state)
    }
}

pub fn speech_language_code(language: &str) -> Option<&'static str> {
    use mumo_core::language::{find_language, language_of_tag};
    find_language(language)
        .or_else(|| language_of_tag(language))
        .map(|lang| lang.code)
}

pub enum SpeechEvent {
    Updated,
    SystemVoicesUpdated { error: Option<String> },
    CatalogUpdated { id: String, prefetch: bool },
    Error(String),
}

pub(crate) fn speech_error_message(error: String) -> String {
    if let Some((code, detail)) = error.split_once(':') {
        match code {
            "tts.windows_start" => {
                return ui_fmt!("speech_controller.error.windows_start", detail = detail);
            }
            "tts.windows_list" => {
                return ui_fmt!("speech_controller.error.windows_list", detail = detail);
            }
            "tts.windows_synthesis" => {
                return ui_fmt!("speech_controller.error.windows_synthesis", detail = detail);
            }
            "tts.auth" => return ui_fmt!("speech_controller.error.auth", detail = detail),
            "tts.status" => return ui_fmt!("speech_controller.error.status", detail = detail),
            _ => {}
        }
    }
    match error.as_str() {
        "tts.credentials" => ui_text!("speech_controller.error.credentials"),
        "tts.read_key" => ui_text!("speech_controller.error.read_key"),
        "tts.invalid_key" => ui_text!("speech_controller.error.invalid_key"),
        "tts.save_key" => ui_text!("speech_controller.error.save_key"),
        "tts.delete_key" => ui_text!("speech_controller.error.delete_key"),
        "tts.windows_only" => ui_text!("speech_controller.error.windows_only"),
        "tts.windows_interrupted" => ui_text!("speech_controller.error.windows_interrupted"),
        "tts.windows_voice" => ui_text!("speech_controller.error.windows_voice"),
        "tts.windows_size" => ui_text!("speech_controller.error.windows_size"),
        "tts.windows_truncated" => ui_text!("speech_controller.error.windows_truncated"),
        "tts.interrupted" => ui_text!("speech_controller.error.interrupted"),
        "tts.wav" => ui_text!("speech_controller.error.wav"),
        "tts.decode" => ui_text!("speech_controller.error.decode"),
        "tts.output" => ui_text!("speech_controller.error.output"),
        "tts.voice_id" => ui_text!("speech_controller.error.voice_id"),
        "tts.style_id" => ui_text!("speech_controller.error.style_id"),
        "tts.gemini_key" => ui_text!("speech_controller.error.gemini_key"),
        "tts.gemini_empty" => ui_text!("speech_controller.error.gemini_empty"),
        "tts.gemini_format" => ui_text!("speech_controller.error.gemini_format"),
        "tts.gemini_size" => ui_text!("speech_controller.error.gemini_size"),
        "tts.url" => ui_text!("speech_controller.error.url"),
        "tts.url_parts" => ui_text!("speech_controller.error.url_parts"),
        "tts.fixed_url" => ui_text!("speech_controller.error.fixed_url"),
        "tts.missing_url" => ui_text!("speech_controller.error.missing_url"),
        "tts.local_only" => ui_text!("speech_controller.error.local_only"),
        "tts.https" => ui_text!("speech_controller.error.https"),
        "tts.path" => ui_text!("speech_controller.error.path"),
        "tts.http" => ui_text!("speech_controller.error.http"),
        "tts.timeout" => ui_text!("speech_controller.error.timeout"),
        "tts.connection" => ui_text!("speech_controller.error.connection"),
        "tts.network" => ui_text!("speech_controller.error.network"),
        "tts.not_found" => ui_text!("speech_controller.error.not_found"),
        "tts.rate_limit" => ui_text!("speech_controller.error.rate_limit"),
        "tts.unavailable" => ui_text!("speech_controller.error.unavailable"),
        "tts.response_size" => ui_text!("speech_controller.error.response_size"),
        "tts.response_format" => ui_text!("speech_controller.error.response_format"),
        "tts.engine" => ui_text!("speech_controller.error.engine"),
        "tts.manual_voice" => ui_text!("speech_controller.error.manual_voice"),
        "tts.model" => ui_text!("speech_controller.error.model"),
        "tts.id" => ui_text!("speech_controller.error.id"),
        "tts.empty_text" => ui_text!("speech_controller.error.empty_text"),
        "tts.invalid_text" => ui_text!("speech_controller.error.invalid_text"),
        "tts.rate" => ui_text!("speech_controller.error.rate"),
        "tts.voice" => ui_text!("speech_controller.error.voice"),
        "tts.missing_voice" => ui_text!("speech_controller.error.missing_voice"),
        tts::ANIWAFFLE_CREDIT_ERROR => ui_text!("settings.speech.aniwaffle.credit"),
        tts::ANIWAFFLE_LENGTH_ERROR => ui_text!("settings.speech.aniwaffle.length"),
        tts::ANIWAFFLE_KEY_ERROR => ui_text!("settings.speech.aniwaffle.key"),
        tts::ANIWAFFLE_ENDPOINT_ERROR => ui_text!("settings.speech.aniwaffle.endpoint"),
        _ => return error,
    }
    .to_owned()
}

mod catalog;
use catalog::SpeechCatalog;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum OsVoicesStatus {
    Loading,
    #[default]
    Loaded,
    Failed,
}

#[derive(Default)]
struct SystemVoices {
    status: OsVoicesStatus,
    voices: Arc<[Voice]>,
}

impl SystemVoices {
    fn begin(&mut self) -> bool {
        if self.status == OsVoicesStatus::Loading {
            return false;
        }
        self.status = OsVoicesStatus::Loading;
        true
    }

    fn finish(&mut self, result: Result<Vec<Voice>, String>) -> Option<String> {
        match result {
            Ok(voices) => {
                self.voices = voices.into();
                self.status = OsVoicesStatus::Loaded;
                None
            }
            Err(err) => {
                self.voices = Arc::default();
                self.status = OsVoicesStatus::Failed;
                Some(err)
            }
        }
    }
}

/// Manages active TTS playback (both Windows OS system voices and external engines),
/// voice lists per connection, and status updates on the UI thread.
pub struct SpeechController {
    service: Arc<Service>,
    runtime: TokioHandle,
    pub(crate) gemini_providers: Vec<SavedTtsConnection>,
    engines: Vec<tts::EngineInfo>,
    system_voices: SystemVoices,
    catalogs: HashMap<String, SpeechCatalog>,
    current: Option<SpeechStatus>,
    generation: u64,
}

impl EventEmitter<SpeechEvent> for SpeechController {}

impl Drop for SpeechController {
    fn drop(&mut self) {
        self.cancel_current();
    }
}

fn request_id(generation: u64) -> String {
    format!("speech-{generation}")
}

impl SpeechController {
    fn cancel_current(&mut self) {
        if self
            .current
            .take()
            .is_some_and(|status| status.state.is_busy())
        {
            // Stop only signals the job. Audio teardown stays on the playback worker.
            let _ = tts_stop(&self.service, request_id(self.generation));
        }
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn new(runtime: TokioHandle, cx: &mut Context<Self>) -> Self {
        let mut controller = Self {
            service: Arc::new(Service::default()),
            runtime,
            gemini_providers: Vec::new(),
            engines: tts_engines(),
            system_voices: SystemVoices::default(),
            catalogs: HashMap::new(),
            current: None,
            generation: 0,
        };
        controller.load_system_voices(cx);
        controller
    }

    pub fn connections(&self, settings: &SettingsFile) -> Vec<SavedTtsConnection> {
        let mut connections = load_connections(settings);
        // Filter only the active view. Saving another connection must preserve legacy entries.
        connections.retain(|conn| self.engine_meta(&conn.kind).is_some());
        for conn in &mut connections {
            let discovered = self
                .catalog(conn)
                .and_then(|catalog| catalog.models.as_deref())
                .unwrap_or_default();
            conn.populate_models(discovered);
        }
        connections.extend_from_slice(&self.gemini_providers);
        connections
    }

    pub(crate) fn presets(&self) -> impl Iterator<Item = SpeechPreset> + '_ {
        self.engines.iter().flat_map(|engine| {
            engine
                .settings
                .presets
                .iter()
                .map(move |preset| SpeechPreset {
                    name: if engine.kind == Engine::SpeechApi && preset.model.is_none() {
                        ui_text!("settings.speech.engine.speech_api")
                    } else {
                        preset.name
                    },
                    kind: engine.kind,
                    url: preset.url,
                    model: preset.model,
                })
        })
    }

    pub fn engine_meta(&self, kind: &str) -> Option<&tts::EngineSettings> {
        let kind = Engine::from_id(kind)?;
        self.engines
            .iter()
            .find(|entry| entry.kind == kind)
            .map(|entry| &entry.settings)
    }

    pub fn system_voices(&self) -> &[Voice] {
        &self.system_voices.voices
    }

    pub(crate) fn system_voice_snapshot(&self) -> (OsVoicesStatus, Arc<[Voice]>) {
        (
            self.system_voices.status,
            Arc::clone(&self.system_voices.voices),
        )
    }

    pub fn status(&self, slot_id: &str) -> Option<&SpeechPlaybackState> {
        self.current
            .as_ref()
            .filter(|status| status.slot_id == slot_id)
            .map(|status| &status.state)
    }

    pub fn route_available(
        &self,
        conn: &SavedTtsConnection,
        route: &SavedTtsRoute,
        code: &str,
    ) -> bool {
        let Some(meta) = self.engine_meta(&conn.kind) else {
            return false;
        };
        if !conn.supports_language(code)
            || self
                .catalog(conn)
                .is_some_and(|catalog| catalog.missing_key)
        {
            return false;
        }
        let Some(id) = route
            .voice_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        else {
            return false;
        };
        let voices = self.voices_for_connection(conn);
        allows_voice_input(meta, self.voice_error(conn).is_some(), voices)
            || voices.is_none_or(|voices| {
                voices
                    .iter()
                    .any(|voice| voice.id == id && voice_matches(voice, code))
            })
    }

    pub fn controls(&self, settings: &SettingsFile) -> SpeechControls {
        let mut languages: HashSet<_> = self
            .system_voices()
            .iter()
            .filter_map(|voice| {
                mumo_core::language::language_of_tag(&voice.language.as_deref()?.replace('_', "-"))
            })
            .map(|lang| lang.code)
            .collect();
        let routes = load_routes(settings);
        if !routes.is_empty() {
            let connections = self.connections(settings);
            for (code, route) in routes {
                if let Some(conn) = connections
                    .iter()
                    .find(|conn| conn.id == route.connection_id)
                    && let Some(lang) = mumo_core::language::language_of_tag(&code)
                {
                    if self.route_available(conn, &route, lang.code) {
                        languages.insert(lang.code);
                    } else {
                        languages.remove(lang.code);
                    }
                }
            }
        }
        SpeechControls {
            active: self.current.clone(),
            languages,
        }
    }

    pub fn is_busy(&self, slot_id: &str) -> bool {
        self.status(slot_id)
            .is_some_and(SpeechPlaybackState::is_busy)
    }

    pub(crate) fn load_system_voices(&mut self, cx: &mut Context<Self>) {
        if !self.system_voices.begin() {
            return;
        }
        let runtime = self.runtime.clone();
        let connection = Connection {
            id: "system".into(),
            name: ui_text!("speech_controller.os_voice").into(),
            kind: Engine::System,
            url: None,
            model: None,
        };
        cx.spawn(async move |weak: gpui_kit::WeakEntity<Self>, cx| {
            let result = runtime
                .spawn(async move { tts_list_voices(connection).await })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                let error = this.system_voices.finish(result).map(speech_error_message);
                cx.emit(SpeechEvent::SystemVoicesUpdated { error });
                cx.notify();
            });
        })
        .detach();
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.cancel_current();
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
        let rate = settings
            .extra
            .get("ttsRate")
            .and_then(Value::as_f64)
            .unwrap_or(1.0) as f32;
        let connections = self.connections(settings);
        let routes = load_routes(settings);
        let os_voices = load_os_voices(settings);

        let external = routes.get(&lang_code).and_then(|route| {
            connections
                .iter()
                .find(|c| c.id == route.connection_id)
                .map(|conn| (conn, route))
        });
        let (connection, voice_id, gemini_provider_id) = if let Some((conn, route)) = external {
            if !self.route_available(conn, route, &lang_code) {
                return;
            }
            let Some(parsed) = conn.for_route(route) else {
                return;
            };
            (
                parsed,
                route
                    .voice_id
                    .as_deref()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                conn.gemini_provider_id.clone(),
            )
        } else {
            let Some(chosen) = pick_os_voice(
                self.system_voices(),
                &lang_code,
                os_voices.get(&lang_code).map(String::as_str),
            ) else {
                return;
            };
            (
                Connection {
                    id: "system".into(),
                    name: ui_text!("speech_controller.os_voice").into(),
                    kind: Engine::System,
                    url: None,
                    model: None,
                },
                chosen,
                None,
            )
        };

        self.cancel_current();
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
            id: request_id(play_gen),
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

        let playback = tts_start(&service, request, raw_tx);
        runtime.spawn(async move {
            match playback.await {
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
                            InternalEvent::Native(PlaybackEvent::Playing) => {
                                this.current = Some(SpeechStatus {
                                    slot_id: slot_id.clone(),
                                    state: SpeechPlaybackState::Playing,
                                });
                                cx.emit(SpeechEvent::Updated);
                                cx.notify();
                                true
                            }
                            InternalEvent::Failed(err) => {
                                let err = speech_error_message(err);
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
                                    Some(SpeechPlaybackState::Error(_))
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

pub fn voice_matches(voice: &Voice, code: &str) -> bool {
    voice
        .language
        .as_deref()
        .is_none_or(|lang| mumo_core::tts::voice_language_rank(code, lang).is_some())
}

fn pick_os_voice(voices: &[Voice], code: &str, saved: Option<&str>) -> Option<String> {
    voices
        .iter()
        .filter_map(|v| {
            let rank = mumo_core::tts::voice_language_rank(code, v.language.as_deref()?)?;
            let preferred = saved.is_some_and(|id| id == v.id || id == v.label);
            Some(((!preferred, rank), v))
        })
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, v)| v.id.clone())
}

#[allow(dead_code)]
fn _entity_check(_: &Entity<SpeechController>) {}

#[cfg(test)]
mod tests;
