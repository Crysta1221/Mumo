#[cfg(windows)]
mod com;
#[cfg(windows)]
mod editors;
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

use std::{path::PathBuf, sync::Arc};

use tokio::sync::mpsc::UnboundedSender;

use engine::Family;
pub use engine::{Engine, EngineInfo};
use keys::read_key;
use playback::speak;
pub use types::{Connection, PlaybackEvent, Request, Voice, voice_language_rank};
use validate::{validate_id, validate_request};

/// Every speech engine and what the settings screens need to know about it.
pub fn tts_engines() -> Vec<engine::EngineInfo> {
    engine::all_info()
}

pub async fn tts_detect_executable(kind: Engine) -> Result<Option<PathBuf>, String> {
    #[cfg(windows)]
    return Ok(editors::CliProduct::for_kind(kind)?.detect());
    #[cfg(not(windows))]
    {
        let _ = kind;
        Err("この読み上げエンジンは Windows で使用できます。".into())
    }
}

pub fn tts_validate_executable(kind: Engine, path: PathBuf) -> Result<PathBuf, String> {
    #[cfg(windows)]
    return editors::CliProduct::for_kind(kind)?.validate(path);
    #[cfg(not(windows))]
    {
        let _ = (kind, path);
        Err("この読み上げエンジンは Windows で使用できます。".into())
    }
}

pub async fn tts_list_voices(connection: Connection) -> Result<Vec<Voice>, String> {
    validate_id(&connection.id)?;
    if matches!(connection.kind.family(), Family::Http | Family::Bouyomi) {
        let key = if connection.kind == Engine::SpeechApi {
            read_key(&connection.id)?
        } else {
            None
        };
        return remote::list_voices(&connection, key.as_deref()).await;
    }
    #[cfg(windows)]
    {
        if connection.kind == Engine::System {
            return os_windows::voices().await;
        }
        tokio::task::spawn_blocking(move || {
            if connection.kind.family() == Family::Com {
                com::list_voices(&connection)
            } else {
                editors::list_voices(&connection)
            }
        })
        .await
        .map_err(|_| "音声一覧を取得できませんでした。")?
    }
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

    #[cfg(windows)]
    use super::playback::play_ordered;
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

    #[cfg(windows)]
    #[test]
    #[ignore = "requires VOICEPEAK and a Windows audio output device"]
    fn installed_voicepeak_reaches_native_playback() {
        let connection = Connection {
            id: "voicepeak".into(),
            name: "VOICEPEAK".into(),
            kind: Engine::Voicepeak,
            url: None,
            model: None,
            executable: None,
        };
        let voices = editors::list_voices(&connection).unwrap();
        let service = Service::default();
        let job = service.begin("voicepeak-check".into()).unwrap();
        let request = Request {
            gemini_provider_id: None,
            id: job.id.clone(),
            connection,
            voice_id: voices[0].id.clone(),
            text: "読み上げのテストです。".into(),
            language: "ja".into(),
            rate: 1.2,
        };
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        play_ordered(&service, &job, request, None, sender).unwrap();
        assert!(matches!(receiver.try_recv(), Ok(PlaybackEvent::Playing)));
    }
}
