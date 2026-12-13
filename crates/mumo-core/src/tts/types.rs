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
    #[cfg_attr(not(windows), allow(dead_code))]
    pub executable: Option<String>,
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

#[derive(Serialize)]
pub struct Voice {
    pub id: String,
    pub label: String,
    pub language: Option<String>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum PlaybackEvent {
    Playing,
    Sent,
}
