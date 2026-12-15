pub(super) mod aniwaffle;
pub(super) mod coeiroink;
pub(super) mod gemini;
mod http;
pub(super) mod speech_api;
pub(super) mod voicevox;

pub use aniwaffle::{
    ANIWAFFLE_CREDIT_ERROR, ANIWAFFLE_ENDPOINT_ERROR, ANIWAFFLE_KEY_ERROR, ANIWAFFLE_LENGTH_ERROR,
};

pub use gemini::DEFAULT_GEMINI_MODEL;

use super::{Connection, TtsModel, Voice};
#[cfg(any(windows, test))]
use super::{Request, engine::Audio};

pub(super) async fn list_models(
    connection: &Connection,
    key: Option<&str>,
) -> Result<Vec<TtsModel>, String> {
    connection.kind.spec().models.load(connection, key).await
}

pub(super) async fn list_voices(
    connection: &Connection,
    key: Option<&str>,
) -> Result<Vec<Voice>, String> {
    connection.kind.spec().voices.load(connection, key).await
}

#[cfg(any(windows, test))]
pub(super) async fn synthesize(request: &Request, key: Option<&str>) -> Result<Audio, String> {
    let run = request
        .connection
        .kind
        .spec()
        .synthesize
        .ok_or("読み上げエンジンを確認できませんでした。")?;
    run(request, key).await
}

#[cfg(test)]
mod tests;
