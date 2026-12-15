use std::{future::Future, pin::Pin};

use serde::{Deserialize, Serialize};

#[cfg(any(windows, test))]
use super::Request;
use super::{Connection, TtsModel, Voice, remote};

// The declaration order is the order in the Add Connection picker.
macro_rules! engines {
    ($($variant:ident [$id:literal] => $spec:path),+ $(,)?) => {
        /// Serialized names are persisted in speech connections.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Engine {
            System,
            $(#[serde(rename = $id)] $variant),+
        }

        const EXTERNAL: &[Engine] = &[$(Engine::$variant),+];

        impl Engine {
            pub fn id(self) -> &'static str {
                match self {
                    Self::System => "system",
                    $(Self::$variant => $id),+
                }
            }

            pub fn from_id(id: &str) -> Option<Self> {
                match id {
                    "system" => Some(Self::System),
                    $($id => Some(Self::$variant)),+,
                    _ => None,
                }
            }

            pub(super) fn spec(self) -> &'static EngineSpec {
                match self {
                    Self::System => &SYSTEM,
                    $(Self::$variant => &$spec),+
                }
            }
        }
    };
}

engines! {
    Voicevox ["voicevox"] => remote::voicevox::SPEC,
    Coeiroink ["coeiroink"] => remote::coeiroink::SPEC,
    SpeechApi ["speech_api"] => remote::speech_api::SPEC,
    Aniwaffle ["aniwaffle"] => remote::aniwaffle::SPEC,
    Gemini ["gemini"] => remote::gemini::SPEC,
}

/// How a voice is chosen.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VoiceChoice {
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
    /// An absent model uses the provider's default.
    Optional,
}

/// What a connection's address looks like.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Address {
    /// A web URL: HTTPS, or HTTP on this PC.
    Http,
    /// A URL on this PC only.
    LocalHttp,
}

/// How the connection authenticates with an API key.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeyRule {
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing_message: Option<&'static str>,
}

/// A named starting point for a connection: a vendor on an engine, with its usual address.
#[derive(Clone, Copy, Serialize)]
pub struct Preset {
    pub name: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<&'static str>,
}

pub(super) const fn preset(
    name: &'static str,
    url: Option<&'static str>,
    model: Option<&'static str>,
) -> Preset {
    Preset { name, url, model }
}

/// Everything the settings screens need to know about an engine.
#[derive(Serialize)]
pub struct EngineInfo {
    pub kind: Engine,
    group: &'static str,
    #[serde(flatten)]
    pub settings: EngineSettings,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineSettings {
    pub label: &'static str,
    pub voice: VoiceChoice,
    pub manual_voice_fallback: bool,
    pub model_choice: ModelChoice,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<Address>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<ApiKeyRule>,
    pub always_show_label: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<&'static str>,
    pub presets: &'static [Preset],
    #[serde(skip)]
    pub(super) default_url: Option<&'static str>,
    #[serde(skip)]
    pub(super) languages: &'static [&'static str],
}

impl EngineSettings {
    pub(super) const fn new(label: &'static str, presets: &'static [Preset]) -> Self {
        Self {
            label,
            voice: VoiceChoice::List,
            manual_voice_fallback: false,
            model_choice: ModelChoice::None,
            address: None,
            api_key: None,
            always_show_label: false,
            hint: None,
            presets,
            default_url: None,
            languages: &[],
        }
    }
}

type Call<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;
type List<T> = for<'a> fn(&'a Connection, Option<&'a str>) -> Call<'a, Vec<T>>;

pub(super) enum Catalog<T: 'static> {
    None,
    BuiltIn(fn() -> &'static [T]),
    Remote(List<T>),
}

impl<T: Clone + 'static> Catalog<T> {
    pub(super) fn is_remote(&self) -> bool {
        matches!(self, Self::Remote(_))
    }

    pub(super) fn built_in(&self) -> Option<&'static [T]> {
        match self {
            Self::BuiltIn(list) => Some(list()),
            _ => None,
        }
    }

    pub(super) async fn load(
        &self,
        connection: &Connection,
        key: Option<&str>,
    ) -> Result<Vec<T>, String> {
        match self {
            Self::Remote(load) => load(connection, key).await,
            _ => Ok(self.built_in().unwrap_or_default().to_vec()),
        }
    }
}

#[cfg(any(windows, test))]
pub(super) type Audio = (Vec<u8>, f32);
#[cfg(any(windows, test))]
type Synthesize = for<'a> fn(&'a Request, Option<&'a str>) -> Call<'a, Audio>;

pub(super) struct EngineSpec {
    pub settings: EngineSettings,
    pub voices: Catalog<Voice>,
    pub models: Catalog<TtsModel>,
    #[cfg(any(windows, test))]
    pub synthesize: Option<Synthesize>,
    #[cfg(windows)]
    pub linked_provider_key: bool,
}

impl EngineSpec {
    pub const fn new(settings: EngineSettings) -> Self {
        Self {
            settings,
            models: Catalog::None,
            voices: Catalog::None,
            #[cfg(any(windows, test))]
            synthesize: None,
            #[cfg(windows)]
            linked_provider_key: false,
        }
    }

    pub fn voices_use_key(&self) -> bool {
        self.settings.api_key.is_some() && self.voices.is_remote()
    }

    pub fn models_use_key(&self) -> bool {
        self.settings.api_key.is_some() && self.models.is_remote()
    }
}

const SYSTEM: EngineSpec = EngineSpec::new(EngineSettings::new("OS 標準", &[]));

impl Engine {
    pub(super) fn needs_voice(self) -> bool {
        self != Self::System
    }

    pub fn model_choice(self) -> ModelChoice {
        self.spec().settings.model_choice
    }

    pub fn supports_model_discovery(self) -> bool {
        self.spec().models.is_remote()
    }

    pub fn known_models(self) -> Vec<TtsModel> {
        self.spec().models.built_in().unwrap_or_default().to_vec()
    }

    pub fn built_in_voices(self) -> Option<&'static [Voice]> {
        self.spec().voices.built_in()
    }

    pub fn supports_language(self, code: &str) -> bool {
        let tag = code.split(['-', '_']).next().unwrap_or_default();
        let allowed = self.spec().settings.languages;
        allowed.is_empty() || allowed.iter().any(|lang| lang.eq_ignore_ascii_case(tag))
    }

    #[cfg(windows)]
    pub(super) fn uses_key(self) -> bool {
        self.spec().settings.api_key.is_some()
    }

    fn info(self) -> EngineInfo {
        EngineInfo {
            kind: self,
            group: "api",
            settings: self.spec().settings,
        }
    }
}

pub(super) fn all_info() -> Vec<EngineInfo> {
    EXTERNAL.iter().copied().map(Engine::info).collect()
}

#[cfg(test)]
mod tests;
