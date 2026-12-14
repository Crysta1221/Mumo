mod engine;
#[cfg(windows)]
mod os_windows;
mod remote;

mod playback;
mod service;
mod types;
mod validate;

pub const DEFAULT_GEMINI_MODEL: &str = "gemini-3.8-flash-tts";

pub mod keys;
pub use keys::{tts_has_key, tts_store_key};

pub use remote::gemini_voices;
pub use service::Service;

use std::sync::Arc;

use tokio::sync::mpsc::UnboundedSender;

pub use engine::{Engine, EngineInfo};
use keys::read_key;
use playback::speak;
pub use types::{Connection, PlaybackEvent, Request, Voice, voice_language_rank};
use validate::{validate_id, validate_request};

/// Every speech engine and what the settings screens need to know about it.
pub fn tts_engines() -> Vec<engine::EngineInfo> {
    engine::all_info()
}

pub async fn tts_list_voices(connection: Connection) -> Result<Vec<Voice>, String> {
    validate_id(&connection.id)?;
    if connection.kind != Engine::System {
        let key = if connection.kind == Engine::SpeechApi {
            read_key(&connection.id)?
        } else {
            None
        };
        return remote::list_voices(&connection, key.as_deref()).await;
    }
    #[cfg(windows)]
    return os_windows::voices().await;
    #[cfg(not(windows))]
    Err("この読み上げエンジンは Windows で使用できます。".into())
}

pub async fn tts_start(
    service: &Arc<Service>,
    request: Request,
    on_event: UnboundedSender<PlaybackEvent>,
) -> Result<(), String> {
    validate_request(&request)?;
    let Some(job) = service.begin(request.id.clone()) else {
        return Ok(());
    };
    let result = speak(service, &job, request, on_event).await;
    service.finish(&job);
    if job.is_cancelled() { Ok(()) } else { result }
}

pub fn tts_stop(service: &Arc<Service>, id: String) -> Result<(), String> {
    validate_id(&id)?;
    service.stop(id);
    Ok(())
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn stopped_id_cannot_start_after_ipc_reordering() {
        let service = Service::default();
        service.stop("first".into());
        assert!(service.begin("first".into()).is_none());
        assert!(service.begin("second".into()).is_some());
    }

    #[test]
    fn finishing_an_old_job_cannot_clear_a_new_job() {
        let service = Service::default();
        let first = service.begin("first".into()).unwrap();
        let second = service.begin("second".into()).unwrap();
        assert!(first.is_cancelled());
        service.finish(&first);
        service.stop("second".into());
        assert!(second.is_cancelled());
    }
}
