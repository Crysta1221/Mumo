mod aniwaffle;
mod gemini;
mod http;

pub use aniwaffle::{
    ANIWAFFLE_CREDIT_ERROR, ANIWAFFLE_ENDPOINT_ERROR, ANIWAFFLE_KEY_ERROR, ANIWAFFLE_LENGTH_ERROR,
};

#[cfg(any(windows, test))]
use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;
#[cfg(any(windows, test))]
use serde_json::json;

#[cfg(any(windows, test))]
use crate::tts::Request;
use crate::tts::engine::Engine;
use crate::tts::{Connection, Voice};

use aniwaffle::Aniwaffle;
use gemini::GEMINI_VOICES;
#[cfg(any(windows, test))]
use gemini::{GEMINI_ENDPOINT, gemini_audio, gemini_request};
#[cfg(any(windows, test))]
use http::{AUDIO_LIMIT, SYNTH_TIMEOUT, bounded, checked};
use http::{JSON_LIMIT, LIST_TIMEOUT, bearer, client, endpoint, response_json};

#[derive(Deserialize)]
struct VoxSpeaker {
    #[serde(alias = "speakerName")]
    name: String,
    #[serde(default, alias = "speakerUuid")]
    speaker_uuid: String,
    styles: Vec<VoxStyle>,
}

#[derive(Deserialize)]
struct VoxStyle {
    #[serde(alias = "styleId")]
    id: i64,
    #[serde(alias = "styleName")]
    name: String,
    #[serde(rename = "type", default)]
    kind: Option<String>,
}

fn vox_voices(speakers: Vec<VoxSpeaker>, coeiroink: bool) -> Vec<Voice> {
    let mut voices = Vec::new();
    for speaker in speakers {
        if coeiroink && (speaker.speaker_uuid.is_empty() || speaker.speaker_uuid.contains(':')) {
            continue;
        }
        for style in speaker.styles {
            if style.kind.as_deref().is_some_and(|kind| kind != "talk") {
                continue;
            }
            voices.push(Voice {
                id: if coeiroink {
                    format!("{}:{}", speaker.speaker_uuid, style.id)
                } else {
                    style.id.to_string()
                },
                label: format!("{}（{}）", speaker.name, style.name),
                language: Some("ja".into()),
            });
        }
    }
    voices
}

fn compatible_voices(value: &Value) -> Result<Vec<Voice>, String> {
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

pub fn gemini_voices() -> Vec<Voice> {
    GEMINI_VOICES
        .iter()
        .map(|name| Voice {
            id: (*name).into(),
            label: (*name).into(),
            language: None,
        })
        .collect()
}

pub(super) async fn list_voices(
    connection: &Connection,
    key: Option<&str>,
) -> Result<Vec<Voice>, String> {
    match connection.kind {
        Engine::Aniwaffle => Aniwaffle::new(connection, key)?.voices().await,
        Engine::Gemini => Ok(gemini_voices()),
        Engine::Voicevox | Engine::Coeiroink => {
            let coeiroink = connection.kind == Engine::Coeiroink;
            let parts: &[&str] = if coeiroink {
                &["v1", "speakers"]
            } else {
                &["speakers"]
            };
            let url = endpoint(connection, parts)?;
            let request = client(&url, LIST_TIMEOUT)?.get(url);
            Ok(vox_voices(
                response_json(request, JSON_LIMIT).await?,
                coeiroink,
            ))
        }
        Engine::SpeechApi => {
            let url = endpoint(connection, &["audio", "voices"])?;
            let request = bearer(client(&url, LIST_TIMEOUT)?.get(url), key);
            compatible_voices(&response_json(request, JSON_LIMIT).await?)
        }
        _ => Err("読み上げエンジンを確認できませんでした。".into()),
    }
}

#[cfg(any(windows, test))]
fn speech_post(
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
pub(super) async fn synthesize(
    request: &Request,
    key: Option<&str>,
) -> Result<(Vec<u8>, f32), String> {
    let connection = &request.connection;
    let (post, playback_rate) = match connection.kind {
        Engine::Voicevox => {
            let speaker: i64 = request
                .voice_id
                .parse()
                .map_err(|_| "音声 ID が正しくありません。")?;
            let speaker = speaker.to_string();
            let mut query_url = endpoint(connection, &["audio_query"])?;
            query_url
                .query_pairs_mut()
                .append_pair("speaker", &speaker)
                .append_pair("text", &request.text);
            let client = client(&query_url, SYNTH_TIMEOUT)?;
            let body: Value = response_json(client.post(query_url), JSON_LIMIT).await?;
            let mut url = endpoint(connection, &["synthesis"])?;
            url.query_pairs_mut().append_pair("speaker", &speaker);
            let post = client.post(url).json(&body);
            (post, request.rate)
        }
        Engine::Coeiroink => {
            let (speaker, style) = request
                .voice_id
                .split_once(':')
                .ok_or("音声 ID が正しくありません。")?;
            let style: i64 = style
                .parse()
                .map_err(|_| "音声スタイル ID が正しくありません。")?;
            let url = endpoint(connection, &["v1", "synthesis"])?;
            let post = client(&url, SYNTH_TIMEOUT)?.post(url).json(&json!({
                "speakerUuid": speaker, "styleId": style, "text": request.text,
                "speedScale": request.rate, "volumeScale": 1, "pitchScale": 0, "intonationScale": 1,
                "prePhonemeLength": 0, "postPhonemeLength": 0, "outputSamplingRate": 44100,
                "sampledIntervalValue": 0, "adjustedF0": [], "processingAlgorithm": "coeiroink",
                "prosodyDetail": [],
            }));
            (post, 1.0)
        }
        Engine::SpeechApi => {
            let url = endpoint(connection, &["audio", "speech"])?;
            let model = connection
                .model
                .as_deref()
                .filter(|model| !model.is_empty())
                .ok_or("読み上げモデルを設定してください。")?;
            let post = speech_post(url, key, request, Some(model), Some(request.rate))?;
            (post, 1.0)
        }
        Engine::Aniwaffle => return Aniwaffle::new(connection, key)?.synthesize(request).await,
        Engine::Gemini => {
            let key = key.ok_or("Gemini の API キーを設定してください。")?;
            let url = Url::parse(GEMINI_ENDPOINT).expect("valid Gemini URL");
            let post = client(&url, SYNTH_TIMEOUT)?
                .post(url)
                .header("x-goog-api-key", key)
                .json(&gemini_request(request));
            let response = response_json(post, (AUDIO_LIMIT * 4 / 3) + JSON_LIMIT).await?;
            return Ok((gemini_audio(&response)?, request.rate));
        }
        _ => return Err("読み上げエンジンを確認できませんでした。".into()),
    };
    let bytes = bounded(checked(post).await?, AUDIO_LIMIT).await?;
    Ok((bytes, playback_rate))
}

#[cfg(test)]
mod tests;
