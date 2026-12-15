use std::sync::Arc;

use tokio::sync::mpsc::UnboundedSender;

#[cfg(windows)]
use super::keys::read_key;
#[cfg(windows)]
use super::remote;
#[cfg(windows)]
use super::service::lock;
use super::service::{Job, Service};
use super::types::{PlaybackEvent, Request};

#[cfg(windows)]
use super::{Engine, os_windows};

pub(super) async fn speak(
    service: &Arc<Service>,
    job: &Arc<Job>,
    request: Request,
    on_event: UnboundedSender<PlaybackEvent>,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        let audio = if request.connection.kind == Engine::System {
            let synthesis = os_windows::synthesize(
                request.text.clone(),
                request.voice_id.clone(),
                request.language.clone(),
                request.rate,
            );
            tokio::select! {
                biased;
                _ = job.cancellation() => return Ok(()),
                result = synthesis => (result?, 1.0),
            }
        } else {
            let key = if request.connection.kind.spec().linked_provider_key
                && let Some(id) = &request.gemini_provider_id
            {
                crate::byok::keys::byok_read_api_key(id.clone()).await?
            } else if request.connection.kind.uses_key() {
                read_key(&request.connection.id)?
            } else {
                None
            };
            tokio::select! {
                biased;
                _ = job.cancellation() => return Ok(()),
                result = remote::synthesize(&request, key.as_deref()) => result?,
            }
        };
        let service = service.clone();
        let job = job.clone();
        tokio::task::spawn_blocking(move || play_ordered(&service, &job, audio, on_event))
            .await
            .map_err(|_| "読み上げ処理が中断されました。")?
    }
    #[cfg(not(windows))]
    {
        let _ = (service, job, request, on_event);
        Err("この読み上げエンジンは Windows で使用できます。".into())
    }
}

#[cfg(windows)]
fn play_ordered(
    service: &Service,
    job: &Job,
    (bytes, rate): (Vec<u8>, f32),
    on_event: UnboundedSender<PlaybackEvent>,
) -> Result<(), String> {
    use std::{io::Cursor, thread, time::Duration};

    // Serialize actual output even when HTTP synthesis overlaps.
    let mut stream = lock(&service.output);
    if job.is_cancelled() {
        return Ok(());
    }
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("読み上げエンジンの応答が WAV 音声ではありません。".into());
    }
    let source = rodio::Decoder::try_from(Cursor::new(bytes))
        .map_err(|_| "読み上げ音声をデコードできませんでした。")?;
    if stream.is_none() {
        let mut device = rodio::DeviceSinkBuilder::open_default_sink()
            .map_err(|_| "音声の出力先を開けませんでした。")?;
        device.log_on_drop(false);
        *stream = Some(device);
    }
    let player = rodio::Player::connect_new(stream.as_ref().expect("initialized stream").mixer());
    player.set_speed(rate);
    if job.is_cancelled() {
        return Ok(());
    }
    player.append(source);
    let _ = on_event.send(PlaybackEvent::Playing);
    while !player.empty() && !job.is_cancelled() {
        thread::sleep(Duration::from_millis(15));
    }
    if job.is_cancelled() {
        player.stop();
    }
    Ok(())
}
