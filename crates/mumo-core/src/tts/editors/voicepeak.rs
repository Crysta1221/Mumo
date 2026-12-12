use std::{
    fs,
    path::Path,
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use crate::tts::{Request, Voice};

use super::cli::{CliProcess, cli_path, command_for};
use super::wav::{bounded_file, speech_chunks, synthesize_wav, temp_directory};
use super::{MAX_NARRATOR_LIST_BYTES, POLL_INTERVAL, VOICEPEAK_LIMIT};

pub(super) fn voicepeak_narrators(executable: &Path) -> Result<Vec<Voice>, String> {
    let directory = temp_directory()?;
    let output = directory.path().join("narrators.txt");
    let output_file = fs::File::create(&output)
        .map_err(|_| "VOICEPEAK の音声一覧を準備できませんでした。".to_string())?;
    let mut command = command_for(executable);
    let mut process = CliProcess(
        command
            .arg("--list-narrator")
            .stdout(output_file)
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "VOICEPEAK の起動に失敗しました。".to_string())?,
    );
    let timeout = Instant::now() + Duration::from_secs(10);
    loop {
        match process.0.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None) if Instant::now() < timeout => thread::sleep(POLL_INTERVAL),
            _ => return Err("VOICEPEAK の音声一覧を取得できませんでした。".into()),
        }
    }
    let names = bounded_file(&output, MAX_NARRATOR_LIST_BYTES)
        .map_err(|_| "VOICEPEAK の音声一覧を読み込めませんでした。".to_string())?;
    let names = std::str::from_utf8(&names)
        .map_err(|_| "VOICEPEAK の音声一覧の文字コードに対応していません。".to_string())?;
    let voices: Vec<_> = names
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| Voice {
            id: name.into(),
            label: name.into(),
            language: Some("ja".into()),
        })
        .collect();
    if voices.is_empty() {
        return Err("VOICEPEAK に利用できるナレーターが見つかりません。".into());
    }
    Ok(voices)
}

pub(super) fn speak_voicepeak(
    request: &Request,
    cancelled: &AtomicBool,
    play: &mut dyn FnMut(Vec<u8>, f32) -> Result<(), String>,
) -> Result<(), String> {
    let executable = cli_path(&request.connection)?;
    if request.voice_id.trim().is_empty() || request.voice_id.starts_with('-') {
        return Err("VOICEPEAK のナレーターを選択してください。".into());
    }
    let directory = temp_directory()?;
    let input = directory.path().join("text.txt");
    let output = directory.path().join("output.wav");
    let speed = ((request.rate * 100.0).round() as u32)
        .clamp(50, 200)
        .to_string();
    for chunk in speech_chunks(&request.text, VOICEPEAK_LIMIT) {
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        if chunk.trim().is_empty() {
            continue;
        }
        fs::write(&input, chunk)
            .map_err(|_| "VOICEPEAK 用のテキストを保存できませんでした。".to_string())?;
        let mut command = command_for(&executable);
        command
            .arg("--text")
            .arg(&input)
            .arg("--narrator")
            .arg(&request.voice_id)
            .arg("--speed")
            .arg(&speed)
            .arg("--out")
            .arg(&output);
        if let Some(audio) = synthesize_wav(command, &output, "VOICEPEAK", false, cancelled)? {
            fs::remove_file(&output)
                .map_err(|_| "VOICEPEAK の一時音声を片付けられませんでした。".to_string())?;
            play(audio, 1.0)?;
        }
    }
    Ok(())
}
