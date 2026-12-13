use std::sync::Arc;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::mpsc::UnboundedSender;

use super::engine::Family;
#[cfg(windows)]
use super::keys::read_key;
use super::remote;
#[cfg(windows)]
use super::service::lock;
use super::service::{Job, Service};
use super::types::{PlaybackEvent, Request};

#[cfg(windows)]
use super::{Engine, com, editors, os_windows};

pub(super) async fn speak(
    service: &Arc<Service>,
    job: &Arc<Job>,
    request: Request,
    on_event: UnboundedSender<PlaybackEvent>,
) -> Result<(), String> {
    if request.connection.kind.family() == Family::Bouyomi {
        tokio::select! {
            biased;
            _ = job.cancellation() => return Ok(()),
            result = remote::send_bouyomi(&request) => result?,
        }
        if !job.is_cancelled() {
            let _ = on_event.send(PlaybackEvent::Sent);
        }
        return Ok(());
    }
    #[cfg(windows)]
    {
        let audio = if request.connection.kind == Engine::System {
            let text = request.text.clone();
            let voice = request.voice_id.clone();
            let language = request.language.clone();
            let rate = request.rate;
            let synthesis = tokio::task::spawn_blocking(move || {
                os_windows::synthesize(&text, &voice, &language, rate)
            });
            tokio::select! {
                biased;
                _ = job.cancellation() => return Ok(()),
                result = synthesis => Some((result.map_err(|_| "音声合成が中断されました。")??, 1.0)),
            }
        } else if request.connection.kind.family() == Family::Http {
            let key = if request.connection.kind == Engine::Gemini
                && let Some(id) = &request.gemini_provider_id
            {
                crate::byok::keys::byok_read_api_key(id.clone()).await?
            } else if request.connection.kind.uses_key() {
                read_key(&request.connection.id)?
            } else {
                None
            };
            let audio = tokio::select! {
                biased;
                _ = job.cancellation() => return Ok(()),
                result = remote::synthesize(&request, key.as_deref()) => result?,
            };
            Some(audio)
        } else {
            None
        };
        let service = service.clone();
        let job = job.clone();
        tokio::task::spawn_blocking(move || play_ordered(&service, &job, request, audio, on_event))
            .await
            .map_err(|_| "読み上げ処理が中断されました。")?
    }
    #[cfg(not(windows))]
    {
        let _ = (service, request);
        Err("この読み上げエンジンは Windows で使用できます。".into())
    }
}

#[cfg(windows)]
pub(super) fn play_ordered(
    service: &Service,
    job: &Job,
    request: Request,
    audio: Option<(Vec<u8>, f32)>,
    on_event: UnboundedSender<PlaybackEvent>,
) -> Result<(), String> {
    use std::{io::Cursor, thread, time::Duration};

    // Serialize actual output and Editor restoration even when HTTP synthesis overlaps.
    let mut stream = lock(&service.output);
    if job.is_cancelled() {
        return Ok(());
    }
    let did_start = AtomicBool::new(false);
    let started = || {
        if !job.is_cancelled() && !did_start.swap(true, Ordering::AcqRel) {
            let _ = on_event.send(PlaybackEvent::Playing);
        }
    };
    let mut play = |bytes: Vec<u8>, rate| {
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
        let player =
            rodio::Player::connect_new(stream.as_ref().expect("initialized stream").mixer());
        player.set_speed(rate);
        player.append(source);
        started();
        while !player.empty() && !job.is_cancelled() {
            thread::sleep(Duration::from_millis(15));
        }
        if job.is_cancelled() {
            player.stop();
        }
        Ok(())
    };

    if let Some((bytes, rate)) = audio {
        play(bytes, rate)
    } else if request.connection.kind.family() == Family::Com {
        com::speak(&request, &job.cancelled, &mut play, &started)
    } else {
        editors::speak(&request, &job.cancelled, &mut play, &started)
    }
}
