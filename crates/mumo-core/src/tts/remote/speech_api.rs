use serde_json::Value;
#[cfg(any(windows, test))]
use {
    crate::tts::{Request, engine::Audio},
    reqwest::Url,
    serde_json::json,
};

#[cfg(any(windows, test))]
use super::http::{AUDIO_LIMIT, SYNTH_TIMEOUT, bounded, checked};
use super::http::{JSON_LIMIT, LIST_TIMEOUT, bearer, client, endpoint, response_json};
use crate::tts::engine::{
    Address, ApiKeyRule, Catalog, EngineSettings, EngineSpec, ModelChoice, VoiceChoice, preset,
};
use crate::tts::{Connection, Voice};

const DEFAULT_URL: &str = "http://127.0.0.1:8088/v1";

pub(in crate::tts) const SPEC: EngineSpec = EngineSpec {
    voices: Catalog::Remote(|connection, key| Box::pin(voices(connection, key))),
    #[cfg(any(windows, test))]
    synthesize: Some(|request, key| Box::pin(synthesize(request, key))),
    ..EngineSpec::new(EngineSettings {
        default_url: Some(DEFAULT_URL),
        address: Some(Address::Http),
        api_key: Some(ApiKeyRule {
            required: false,
            missing_message: None,
        }),
        voice: VoiceChoice::Manual,
        model_choice: ModelChoice::Manual,
        ..EngineSettings::new(
            "OpenAI Speech 互換",
            &[
                preset("Irodori TTS", Some(DEFAULT_URL), Some("irodori-tts")),
                preset(
                    "OpenAI Speech 互換",
                    Some("https://api.openai.com/v1"),
                    None,
                ),
            ],
        )
    })
};

async fn voices(connection: &Connection, key: Option<&str>) -> Result<Vec<Voice>, String> {
    let url = endpoint(connection, &["audio", "voices"])?;
    let request = bearer(client(&url, LIST_TIMEOUT)?.get(url), key);
    compatible_voices(&response_json(request, JSON_LIMIT).await?)
}

pub(super) fn compatible_voices(value: &Value) -> Result<Vec<Voice>, String> {
    let entries = value
        .as_array()
        .or_else(|| value.get("data").and_then(Value::as_array))
        .or_else(|| value.get("voices").and_then(Value::as_array))
        .ok_or("接続先は音声一覧の取得に対応していません。音声 ID を入力してください。")?;
    Ok(entries
        .iter()
        .filter_map(|entry| {
            let id = entry
                .as_str()
                .or_else(|| entry["id"].as_str())
                .or_else(|| entry["voice_id"].as_str())?;
            if id.is_empty() {
                return None;
            }
            Some(Voice {
                id: id.into(),
                label: entry["name"].as_str().unwrap_or(id).into(),
                language: None,
            })
        })
        .collect())
}

#[cfg(any(windows, test))]
pub(super) fn speech_post(
    url: Url,
    key: Option<&str>,
    request: &Request,
    model: Option<&str>,
    speed: Option<f32>,
) -> Result<reqwest::RequestBuilder, String> {
    let mut body = json!({
        "voice": request.voice_id, "input": request.text, "response_format": "wav",
    });
    if let Some(model) = model {
        body["model"] = json!(model);
    }
    if let Some(speed) = speed {
        body["speed"] = json!(speed);
    }
    Ok(bearer(client(&url, SYNTH_TIMEOUT)?.post(url), key).json(&body))
}

#[cfg(any(windows, test))]
async fn synthesize(request: &Request, key: Option<&str>) -> Result<Audio, String> {
    let connection = &request.connection;
    let url = endpoint(connection, &["audio", "speech"])?;
    let model = connection
        .model
        .as_deref()
        .filter(|model| !model.is_empty())
        .ok_or("読み上げモデルを設定してください。")?;
    let post = speech_post(url, key, request, Some(model), Some(request.rate))?;
    Ok((bounded(checked(post).await?, AUDIO_LIMIT).await?, 1.0))
}
