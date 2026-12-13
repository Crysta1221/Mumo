#[cfg(any(windows, test))]
use base64::{Engine, engine::general_purpose::STANDARD};
#[cfg(any(windows, test))]
use serde_json::{Value, json};

#[cfg(any(windows, test))]
use crate::tts::Request;

#[cfg(any(windows, test))]
use super::http::AUDIO_LIMIT;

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
        "model": request.connection.model.as_deref().filter(|model| !model.is_empty()).unwrap_or(crate::tts::DEFAULT_GEMINI_MODEL),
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
