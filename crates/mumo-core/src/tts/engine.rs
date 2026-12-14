use serde::{Deserialize, Serialize};

/// Serialized names are persisted in speech connections.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    /// Built-in Windows speech used when no external connection is selected.
    System,
    Voicevox,
    Coeiroink,
    SpeechApi,
    Aniwaffle,
    Gemini,
}

/// The order the connection list offers the engines in.
const ALL: [Engine; 5] = [
    Engine::Voicevox,
    Engine::Coeiroink,
    Engine::SpeechApi,
    Engine::Aniwaffle,
    Engine::Gemini,
];

pub(super) const ANIWAFFLE_URL: &str = "https://aniwaffle.com/v1";

/// How a voice is chosen.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum VoiceChoice {
    /// From the list the engine returns.
    List,
    /// Typed by hand.
    Manual,
}

/// How the connection chooses a synthesis model, independently of its voice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelChoice {
    #[default]
    None,
    /// The connection must specify a model ID.
    Manual,
    /// Keep an existing model override without prompting for one.
    Optional,
}

/// What a connection's address looks like.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Address {
    /// A web URL: HTTPS, or HTTP on this PC.
    Http,
    /// A URL on this PC only.
    LocalHttp,
}

/// How the connection authenticates with an API key.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiKeyRule {
    required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    missing_message: Option<&'static str>,
}

/// A named starting point for a connection: a vendor on an engine, with its usual address.
#[derive(Serialize)]
struct Preset {
    name: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<&'static str>,
}

fn preset(name: &'static str, url: Option<&'static str>, model: Option<&'static str>) -> Preset {
    Preset { name, url, model }
}

/// Everything the settings screens need to know about an engine.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInfo {
    kind: Engine,
    label: &'static str,
    group: &'static str,
    voice: VoiceChoice,
    manual_voice_fallback: bool,
    model_choice: ModelChoice,
    #[serde(skip_serializing_if = "Option::is_none")]
    address: Option<Address>,
    #[serde(skip_serializing_if = "Option::is_none")]
    api_key: Option<ApiKeyRule>,
    /// The list shows the label under the name even when the name is the preset's own.
    always_show_label: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'static str>,
    presets: Vec<Preset>,
}

impl Engine {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::System => "OS 標準",
            Self::Voicevox => "VOICEVOX 互換",
            Self::Coeiroink => "COEIROINK v2",
            Self::SpeechApi => "OpenAI Speech 互換",
            Self::Aniwaffle => "Aniwaffle",
            Self::Gemini => "Gemini TTS",
        }
    }

    pub(super) fn voice(self) -> VoiceChoice {
        match self {
            Self::SpeechApi => VoiceChoice::Manual,
            _ => VoiceChoice::List,
        }
    }

    pub(super) fn needs_voice(self) -> bool {
        self != Self::System
    }

    pub(super) fn model_choice(self) -> ModelChoice {
        match self {
            Self::SpeechApi | Self::Gemini => ModelChoice::Manual,
            Self::Aniwaffle => ModelChoice::Optional,
            _ => ModelChoice::None,
        }
    }

    fn api_key(self) -> Option<ApiKeyRule> {
        match self {
            Self::SpeechApi => Some(ApiKeyRule {
                required: false,
                missing_message: None,
            }),
            Self::Aniwaffle => Some(ApiKeyRule {
                required: true,
                missing_message: None,
            }),
            Self::Gemini => Some(ApiKeyRule {
                required: true,
                missing_message: Some("Gemini API キーを入力してください"),
            }),
            _ => None,
        }
    }

    /// Whether the connection keeps an API key in the credential store.
    #[cfg(windows)]
    pub(super) fn uses_key(self) -> bool {
        self.api_key().is_some()
    }

    fn address(self) -> Option<Address> {
        match self {
            Self::Voicevox | Self::SpeechApi => Some(Address::Http),
            Self::Coeiroink => Some(Address::LocalHttp),

            _ => None,
        }
    }

    fn hint(self) -> Option<&'static str> {
        match self {
            Self::Gemini => Some("Google の Gemini API に接続します。"),
            _ => None,
        }
    }

    fn presets(self) -> Vec<Preset> {
        match self {
            Self::Voicevox => vec![
                preset("VOICEVOX", Some("http://127.0.0.1:50021"), None),
                preset("VOICEVOX Nemo", Some("http://127.0.0.1:50121"), None),
                preset("AivisSpeech", Some("http://127.0.0.1:10101"), None),
                preset("SHAREVOX", Some("http://127.0.0.1:50025"), None),
                preset("LMROID", Some("http://127.0.0.1:50073"), None),
                preset("ITVOICE", Some("http://127.0.0.1:49540"), None),
            ],
            Self::Coeiroink => vec![preset("COEIROINK v2", Some("http://127.0.0.1:50032"), None)],
            Self::SpeechApi => vec![
                preset(
                    "Irodori TTS",
                    Some("http://127.0.0.1:8088/v1"),
                    Some("irodori-tts"),
                ),
                preset(
                    "OpenAI Speech 互換",
                    Some("https://api.openai.com/v1"),
                    None,
                ),
            ],
            Self::Aniwaffle => vec![preset(self.label(), Some(ANIWAFFLE_URL), None)],
            Self::Gemini => vec![preset(
                "Gemini TTS",
                None,
                Some(crate::tts::DEFAULT_GEMINI_MODEL),
            )],
            _ => vec![preset(self.label(), None, None)],
        }
    }

    fn info(self) -> EngineInfo {
        EngineInfo {
            kind: self,
            label: self.label(),
            group: "api",
            voice: self.voice(),
            manual_voice_fallback: self == Self::Aniwaffle,
            model_choice: self.model_choice(),
            address: self.address(),
            api_key: self.api_key(),
            always_show_label: self == Self::Voicevox,
            hint: self.hint(),
            presets: self.presets(),
        }
    }

    #[cfg(test)]
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Voicevox => "voicevox",
            Self::Coeiroink => "coeiroink",
            Self::SpeechApi => "speech_api",
            Self::Aniwaffle => "aniwaffle",
            Self::Gemini => "gemini",
        }
    }
}

pub(super) fn all_info() -> Vec<EngineInfo> {
    ALL.into_iter().map(Engine::info).collect()
}

#[cfg(test)]
mod tests;
