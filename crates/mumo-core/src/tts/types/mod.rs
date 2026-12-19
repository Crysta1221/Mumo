use super::engine::Engine;
use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    pub kind: Engine,
    pub url: Option<String>,
    pub model: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    #[serde(skip)]
    pub gemini_provider_id: Option<String>,
    pub id: String,
    pub connection: Connection,
    pub voice_id: String,
    pub text: String,
    pub language: String,
    pub rate: f32,
}

/// A synthesis model is selectable independently of the speaker's voice.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct TtsModel {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Serialize)]
pub struct Voice {
    pub id: String,
    pub label: String,
    pub language: Option<String>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum PlaybackEvent {
    Playing,
}

pub fn voice_language_rank(requested: &str, candidate: &str) -> Option<u8> {
    fn primary(tag: &str) -> &str {
        match tag.split('-').next().unwrap_or("") {
            "tl" => "fil",
            "iw" => "he",
            "nb" | "nn" => "no",
            other => other,
        }
    }
    let requested = requested.replace('_', "-").to_ascii_lowercase();
    let candidate = candidate.replace('_', "-").to_ascii_lowercase();
    if requested.is_empty() || primary(&requested) != primary(&candidate) {
        return None;
    }
    if requested == candidate {
        return Some(0);
    }
    if primary(&requested) == "zh" {
        let traditional = |s: &str| {
            s.split('-')
                .any(|p| matches!(p, "hant" | "tw" | "hk" | "mo"))
        };
        if traditional(&requested) != traditional(&candidate) {
            return None;
        }
    }
    Some(1)
}

#[cfg(test)]
mod tests;
