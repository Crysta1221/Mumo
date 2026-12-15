#[cfg(any(windows, test))]
use base64::{Engine, engine::general_purpose::STANDARD};
#[cfg(any(windows, test))]
use serde_json::{Value, json};

#[cfg(any(windows, test))]
use crate::tts::Request;

use std::sync::LazyLock;

#[cfg(any(windows, test))]
use super::http::{AUDIO_LIMIT, JSON_LIMIT, SYNTH_TIMEOUT, client, response_json};
#[cfg(any(windows, test))]
use crate::tts::engine::Audio;
use crate::tts::{
    TtsModel, Voice,
    engine::{ApiKeyRule, Catalog, EngineSettings, EngineSpec, ModelChoice, preset},
};

pub const DEFAULT_GEMINI_MODEL: &str = "gemini-3.8-flash-tts";

pub(in crate::tts) const SPEC: EngineSpec = EngineSpec {
    models: Catalog::BuiltIn(models),
    voices: Catalog::BuiltIn(voices),
    #[cfg(any(windows, test))]
    synthesize: Some(|request, key| Box::pin(synthesize(request, key))),
    #[cfg(windows)]
    linked_provider_key: true,
    ..EngineSpec::new(EngineSettings {
        api_key: Some(ApiKeyRule {
            required: true,
            missing_message: Some("Gemini API キーを入力してください"),
        }),
        model_choice: ModelChoice::Manual,
        hint: Some("Google の Gemini API に接続します。"),
        ..EngineSettings::new(
            "Gemini TTS",
            &[preset("Gemini TTS", None, Some(DEFAULT_GEMINI_MODEL))],
        )
    })
};

fn models() -> &'static [TtsModel] {
    static MODELS: LazyLock<Vec<TtsModel>> = LazyLock::new(|| {
        crate::byok::models::gemini_speech_models()
            .map(|id| TtsModel {
                id: id.into(),
                name: id.into(),
            })
            .collect()
    });
    MODELS.as_slice()
}

fn voices() -> &'static [Voice] {
    static VOICES: LazyLock<Vec<Voice>> = LazyLock::new(|| {
        GEMINI_VOICES
            .iter()
            .map(|name| Voice {
                id: (*name).into(),
                label: (*name).into(),
                language: None,
            })
            .collect()
    });
    VOICES.as_slice()
}

#[cfg(any(windows, test))]
async fn synthesize(request: &Request, key: Option<&str>) -> Result<Audio, String> {
    let key = key.ok_or("Gemini の API キーを設定してください。")?;
    let url = reqwest::Url::parse(GEMINI_ENDPOINT).expect("valid Gemini URL");
    let post = client(&url, SYNTH_TIMEOUT)?
        .post(url)
        .header("x-goog-api-key", key)
        .json(&gemini_request(request));
    let response = response_json(post, (AUDIO_LIMIT * 4 / 3) + JSON_LIMIT).await?;
    Ok((gemini_audio(&response)?, request.rate))
}

#[cfg(any(windows, test))]
pub(super) const GEMINI_ENDPOINT: &str =
    "https://generativelanguage.googleapis.com/v1beta/interactions";
pub(super) const GEMINI_VOICES: &[&str] = &[
    "Zephyr",
    "Puck",
    "Charon",
    "Kore",
    "Fenrir",
    "Leda",
    "Orus",
    "Aoede",
    "Callirrhoe",
    "Autonoe",
    "Enceladus",
    "Iapetus",
    "Umbriel",
    "Algieba",
    "Despina",
    "Erinome",
    "Algenib",
    "Rasalgethi",
    "Laomedeia",
    "Achernar",
    "Alnilam",
    "Schedar",
    "Gacrux",
    "Pulcherrima",
    "Achird",
    "Zubenelgenubi",
    "Vindemiatrix",
    "Sadachbia",
    "Sadaltager",
    "Sulafat",
];

#[cfg(any(windows, test))]
pub(super) fn gemini_request(request: &Request) -> Value {
    json!({
        "model": request.connection.model.as_deref().filter(|model| !model.is_empty()).unwrap_or(DEFAULT_GEMINI_MODEL),
        "store": false,
        "input": [{"type": "user_input", "content": [{"type": "text", "text": request.text}]}],
        "response_format": {"type": "audio", "mime_type": "audio/wav"},
        "generation_config": {"speech_config": [{"voice": request.voice_id}]},
    })
}

#[cfg(any(windows, test))]
pub(super) fn gemini_audio(response: &Value) -> Result<Vec<u8>, String> {
    let audio = response["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| step["type"] == "model_output")
        .flat_map(|step| step["content"].as_array().into_iter().flatten())
        .filter(|part| part["type"] == "audio")
        .filter_map(|part| part["data"].as_str())
        .next_back()
        .ok_or("Gemini の応答に音声が含まれていません。")?;
    let bytes = STANDARD
        .decode(audio)
        .map_err(|_| "Gemini の音声形式が正しくありません。")?;
    if bytes.len() > AUDIO_LIMIT {
        return Err("Gemini の音声データが大きすぎます。".into());
    }
    Ok(bytes)
}
