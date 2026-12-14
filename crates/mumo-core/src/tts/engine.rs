use serde::{Deserialize, Serialize};

/// Every speech engine a connection can name, and the one place that says what each is: its family, how a voice is
/// chosen, what its connection asks for, and the presets offered for it. The frontend reads all of it through
/// `tts_engines` and keeps no copy, so adding an engine is a variant here plus the code that talks to it.
/// The variant's snake_case name is what is saved in settings, so never rename one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    /// Built-in Windows speech used when no external connection is selected.
    System,
    Voicevox,
    Coeiroink,
    SpeechApi,
    Gemini,
    Voicepeak,
    Softalk,
    Sapi,
    CevioAi,
    CevioCs,
    Aivoice,
    Voiceroid2,
    VoiceroidEx,
    Gynoid,
    Aitalk3,
    Aitalk5,
    Bouyomi,
}

/// The order the connection list offers the engines in.
const ALL: [Engine; 16] = [
    Engine::Voicevox,
    Engine::Coeiroink,
    Engine::SpeechApi,
    Engine::Gemini,
    Engine::Voicepeak,
    Engine::Softalk,
    Engine::Sapi,
    Engine::CevioAi,
    Engine::CevioCs,
    Engine::Aivoice,
    Engine::Voiceroid2,
    Engine::VoiceroidEx,
    Engine::Gynoid,
    Engine::Aitalk3,
    Engine::Aitalk5,
    Engine::Bouyomi,
];

/// How the app reaches an engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Family {
    System,
    /// A web API: it returns audio the app plays.
    Http,
    /// Bouyomi-chan over TCP: the app sends text and the program plays it.
    Bouyomi,
    /// A COM voice (SAPI5, CeVIO, A.I.VOICE).
    #[cfg_attr(not(windows), allow(dead_code))]
    Com,
    /// A program with a command line (VOICEPEAK, SofTalk).
    #[cfg_attr(not(windows), allow(dead_code))]
    Cli,
    /// A program driven through its editor window.
    #[cfg_attr(not(windows), allow(dead_code))]
    Editor,
}

/// Where the connection list files an engine.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Group {
    /// Web APIs.
    Api,
    /// Apps and voices on this PC.
    Windows,
}

/// How a voice is chosen.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum VoiceChoice {
    /// From the list the engine returns.
    List,
    /// Typed by hand.
    Manual,
    /// Not chosen here: the engine plays what its own screen is set to.
    Engine,
}

/// What a connection's address looks like.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Address {
    /// A web URL: HTTPS, or HTTP on this PC.
    Http,
    /// A URL on this PC only.
    LocalHttp,
    /// A TCP address on this PC.
    Tcp,
}

/// The connection has a model ID and an API key.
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
    group: Group,
    voice: VoiceChoice,
    #[serde(skip_serializing_if = "Option::is_none")]
    address: Option<Address>,
    #[serde(skip_serializing_if = "Option::is_none")]
    api_key: Option<ApiKeyRule>,
    /// The connection points at an executable that is found or picked.
    executable: bool,
    /// The app is driven through its editor window.
    editor_controls: bool,
    /// The app plays the text itself, so the button says "send" and the app is told, not waited for.
    sends_only: bool,
    /// The list shows the label under the name even when the name is the preset's own.
    always_show_label: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'static str>,
    presets: Vec<Preset>,
}

const EDITOR_HINT: &str = "実験的な連携です。起動済みのエディターで選んだ声と速度を使います。";

impl Engine {
    pub(super) fn family(self) -> Family {
        match self {
            Self::System => Family::System,
            Self::Voicevox | Self::Coeiroink | Self::SpeechApi | Self::Gemini => Family::Http,
            Self::Bouyomi => Family::Bouyomi,
            Self::Sapi | Self::CevioAi | Self::CevioCs | Self::Aivoice => Family::Com,
            Self::Voicepeak | Self::Softalk => Family::Cli,
            Self::Voiceroid2 | Self::VoiceroidEx | Self::Gynoid | Self::Aitalk3 | Self::Aitalk5 => {
                Family::Editor
            }
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::System => "OS 標準",
            Self::Voicevox => "VOICEVOX 互換",
            Self::Coeiroink => "COEIROINK v2",
            Self::SpeechApi => "OpenAI Speech 互換",
            Self::Gemini => "Gemini TTS",
            Self::Voicepeak => "VOICEPEAK",
            Self::Softalk => "SofTalk",
            Self::Sapi => "Windows SAPI5",
            Self::CevioAi => "CeVIO AI",
            Self::CevioCs => "CeVIO Creative Studio",
            Self::Aivoice => "A.I.VOICE",
            Self::Voiceroid2 => "VOICEROID2",
            Self::VoiceroidEx => "VOICEROID+ EX",
            Self::Gynoid => "ガイノイドTalk",
            Self::Aitalk3 => "かんたん！AITalk3",
            Self::Aitalk5 => "かんたん！AITalk5",
            Self::Bouyomi => "棒読みちゃん",
        }
    }

    pub(super) fn voice(self) -> VoiceChoice {
        match self {
            Self::System => VoiceChoice::List,
            Self::SpeechApi => VoiceChoice::Manual,
            Self::Softalk
            | Self::Bouyomi
            | Self::Voiceroid2
            | Self::VoiceroidEx
            | Self::Gynoid
            | Self::Aitalk3
            | Self::Aitalk5 => VoiceChoice::Engine,
            Self::Voicevox
            | Self::Coeiroink
            | Self::Gemini
            | Self::Voicepeak
            | Self::Sapi
            | Self::CevioAi
            | Self::CevioCs
            | Self::Aivoice => VoiceChoice::List,
        }
    }

    /// Whether a request has to name a voice. False when the engine plays what its own screen is set to.
    pub(super) fn needs_voice(self) -> bool {
        self != Self::System && self.voice() != VoiceChoice::Engine
    }

    fn api_key(self) -> Option<ApiKeyRule> {
        match self {
            Self::SpeechApi => Some(ApiKeyRule {
                required: false,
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
            Self::Bouyomi => Some(Address::Tcp),
            _ => None,
        }
    }

    fn hint(self) -> Option<&'static str> {
        match self {
            Self::Gemini => Some("Google の Gemini API に接続します。"),
            Self::Softalk => Some("SofTalk で選んだ声を使います。"),
            Self::Bouyomi => Some(
                "棒読みちゃんの TCP 連携を有効にしてください。送信後は棒読みちゃん側で再生されます。",
            ),
            Self::Voiceroid2 | Self::VoiceroidEx | Self::Gynoid | Self::Aitalk3 | Self::Aitalk5 => {
                Some(EDITOR_HINT)
            }
            _ => None,
        }
    }

    /// The vendors offered for the engine. An app on this PC has one, named after itself.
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
            Self::Gemini => vec![preset(
                "Gemini TTS",
                None,
                Some(crate::tts::DEFAULT_GEMINI_MODEL),
            )],
            Self::Bouyomi => vec![preset(self.label(), Some("tcp://127.0.0.1:50001"), None)],
            _ => vec![preset(self.label(), None, None)],
        }
    }

    fn info(self) -> EngineInfo {
        EngineInfo {
            kind: self,
            label: self.label(),
            group: match self.family() {
                Family::Http => Group::Api,
                Family::System | Family::Bouyomi | Family::Com | Family::Cli | Family::Editor => {
                    Group::Windows
                }
            },
            voice: self.voice(),
            address: self.address(),
            api_key: self.api_key(),
            executable: self.family() == Family::Cli,
            editor_controls: self.family() == Family::Editor,
            sends_only: self.family() == Family::Bouyomi,
            always_show_label: self == Self::Voicevox,
            hint: self.hint(),
            presets: self.presets(),
        }
    }

    /// The name the frontend and the 32-bit helper use for it.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Voicevox => "voicevox",
            Self::Coeiroink => "coeiroink",
            Self::SpeechApi => "speech_api",
            Self::Gemini => "gemini",
            Self::Voicepeak => "voicepeak",
            Self::Softalk => "softalk",
            Self::Sapi => "sapi",
            Self::CevioAi => "cevio_ai",
            Self::CevioCs => "cevio_cs",
            Self::Aivoice => "aivoice",
            Self::Voiceroid2 => "voiceroid2",
            Self::VoiceroidEx => "voiceroid_ex",
            Self::Gynoid => "gynoid",
            Self::Aitalk3 => "aitalk3",
            Self::Aitalk5 => "aitalk5",
            Self::Bouyomi => "bouyomi",
        }
    }
}

/// Keep legacy connection IDs readable, but offer only HTTP engines for external speech.
pub(super) fn all_info() -> Vec<EngineInfo> {
    ALL.into_iter()
        .filter(|engine| engine.family() == Family::Http)
        .map(Engine::info)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_what_the_frontend_sends() {
        for engine in ALL {
            let parsed: Engine = serde_json::from_str(&format!("\"{}\"", engine.as_str())).unwrap();
            assert_eq!(parsed, engine);
        }
        assert!(serde_json::from_str::<Engine>("\"nope\"").is_err());
    }

    #[test]
    fn only_http_engines_are_offered_with_presets() {
        let infos = all_info();
        let mut kinds: Vec<_> = infos.iter().map(|info| info.kind.as_str()).collect();
        kinds.sort_unstable();
        kinds.dedup();
        assert_eq!(kinds.len(), infos.len());
        assert_eq!(kinds, ["coeiroink", "gemini", "speech_api", "voicevox"]);
        assert!(
            infos
                .iter()
                .flat_map(|info| &info.presets)
                .any(|preset| preset.model == Some("irodori-tts"))
        );
        assert!(
            infos
                .iter()
                .all(|info| !info.presets.is_empty() && !info.label.is_empty())
        );
    }

    #[test]
    fn what_the_frontend_reads_keeps_its_shape() {
        let value = serde_json::to_value(Engine::Gemini.info()).unwrap();
        assert_eq!(value["kind"], "gemini");
        assert_eq!(value["group"], "api");
        assert_eq!(value["voice"], "list");
        assert_eq!(value["apiKey"]["required"], true);
        assert_eq!(value["presets"][0]["model"], "gemini-3.8-flash-tts");
        assert!(value.get("address").is_none());
        let coeiroink = serde_json::to_value(Engine::Coeiroink.info()).unwrap();
        assert_eq!(coeiroink["address"], "local-http");
        let bouyomi = serde_json::to_value(Engine::Bouyomi.info()).unwrap();
        assert_eq!(bouyomi["sendsOnly"], true);
        assert_eq!(bouyomi["voice"], "engine");
    }
}
