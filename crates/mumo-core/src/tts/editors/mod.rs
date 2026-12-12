mod automation;
mod cli;
mod softalk;
mod voicepeak;
mod wav;

pub(in crate::tts) use cli::CliProduct;

use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::tts::engine::Engine;
use crate::tts::{Connection, Request, Voice};

use cli::cli_path;
use softalk::speak_softalk;
use voicepeak::{speak_voicepeak, voicepeak_narrators};

const CURRENT_VOICE: &str = "current";
pub(super) const VOICEPEAK_LIMIT: usize = 140;
pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(30);
pub(super) const SYNTHESIS_TIMEOUT: Duration = Duration::from_secs(120);
pub(super) const MAX_WAV_BYTES: u64 = 32 * 1024 * 1024;
pub(super) const MAX_NARRATOR_LIST_BYTES: u64 = 64 * 1024;

// Wait for the previous request to release its editor or CLI process before using it again.
static EDITOR_JOB: Mutex<()> = Mutex::new(());

pub(super) fn list_voices(connection: &Connection) -> Result<Vec<Voice>, String> {
    match connection.kind {
        Engine::Voicepeak => voicepeak_narrators(&cli_path(connection)?),
        Engine::Softalk => {
            cli_path(connection)?;
            Ok(vec![current_voice()])
        }
        _ => {
            automation::check(connection)?;
            Ok(vec![current_voice()])
        }
    }
}

pub(super) fn speak(
    request: &Request,
    cancelled: &AtomicBool,
    play: &mut dyn FnMut(Vec<u8>, f32) -> Result<(), String>,
    started: &dyn Fn(),
) -> Result<(), String> {
    let _job = EDITOR_JOB.lock().unwrap_or_else(|e| e.into_inner());
    if cancelled.load(Ordering::Acquire) {
        return Ok(());
    }
    match request.connection.kind {
        Engine::Voicepeak => speak_voicepeak(request, cancelled, play),
        Engine::Softalk => speak_softalk(request, cancelled, play),
        _ => automation::speak(request, cancelled, started),
    }
}

fn current_voice() -> Voice {
    Voice {
        id: CURRENT_VOICE.into(),
        label: "本体で選択中の音声".into(),
        language: Some("ja".into()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::wav::{completed_wave, speech_chunks};
    use super::*;

    #[test]
    fn voicepeak_chunks_preserve_text_at_sentence_boundaries() {
        let first = format!("{}。", "あ".repeat(100));
        let text = format!("{first}{}", "🗣️".repeat(130));
        let chunks: Vec<_> = speech_chunks(&text, VOICEPEAK_LIMIT).collect();
        assert_eq!(chunks[0], first);
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.encode_utf16().count() <= VOICEPEAK_LIMIT)
        );
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn a_wave_is_playable_only_after_the_riff_body_is_present() {
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("output.wav");
        let mut bytes = b"RIFF\x3c\x00\x00\x00WAVE".to_vec();
        fs::write(&output, &bytes).unwrap();
        assert!(completed_wave(&output).unwrap().is_none());
        bytes.resize(68, 0);
        fs::write(&output, &bytes).unwrap();
        assert_eq!(completed_wave(&output).unwrap(), Some(bytes));
    }
}
