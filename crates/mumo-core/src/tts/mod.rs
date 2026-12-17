mod engine;
#[cfg(windows)]
mod os_windows;
mod remote;

mod playback;
mod service;
mod types;
mod validate;

pub mod keys;
pub use keys::{tts_has_key, tts_read_key, tts_store_key};

pub use remote::{
    ANIWAFFLE_CREDIT_ERROR, ANIWAFFLE_ENDPOINT_ERROR, ANIWAFFLE_KEY_ERROR, ANIWAFFLE_LENGTH_ERROR,
    DEFAULT_GEMINI_MODEL,
};
pub use service::Service;

use std::sync::Arc;

use tokio::sync::mpsc::UnboundedSender;

pub use engine::{Address, Engine, EngineInfo, EngineSettings, ModelChoice, VoiceChoice};
use keys::read_key;
use playback::speak;
pub use types::{Connection, PlaybackEvent, Request, TtsModel, Voice, voice_language_rank};
use validate::{validate_id, validate_request};

/// Every speech engine and what the settings screens need to know about it.
pub fn tts_engines() -> Vec<engine::EngineInfo> {
    engine::all_info()
}

/// Refresh the provider's catalog without changing the saved model or voice.
pub async fn tts_list_models(connection: Connection) -> Result<Vec<TtsModel>, String> {
    validate_id(&connection.id)?;
    let key = if connection.kind.spec().models_use_key() {
        read_key(&connection.id)?
    } else {
        None
    };
    remote::list_models(&connection, key.as_deref()).await
}

pub async fn tts_list_voices(connection: Connection) -> Result<Vec<Voice>, String> {
    validate_id(&connection.id)?;
    if connection.kind != Engine::System {
        let key = if connection.kind.spec().voices_use_key() {
            read_key(&connection.id)?
        } else {
            None
        };
        return remote::list_voices(&connection, key.as_deref()).await;
    }
    #[cfg(windows)]
    return os_windows::voices().await;
    #[cfg(not(windows))]
    Err("tts.windows_only".into())
}

/// Register in caller order, even when workers poll the futures out of order.
pub fn tts_start(
    service: &Arc<Service>,
    request: Request,
    on_event: UnboundedSender<PlaybackEvent>,
) -> impl Future<Output = Result<(), String>> + use<> {
    let service = Arc::clone(service);
    let pending = validate_request(&request).map(|()| service.begin(request.id.clone()));
    async move {
        let Some(job) = pending? else {
            return Ok(());
        };
        if job.is_cancelled() {
            return Ok(());
        }
        let result = speak(&service, &job, request, on_event).await;
        service.finish(&job);
        if job.is_cancelled() { Ok(()) } else { result }
    }
}

pub fn tts_stop(service: &Arc<Service>, id: String) -> Result<(), String> {
    validate_id(&id)?;
    service.stop(id);
    Ok(())
}

#[cfg(test)]
mod tests;
