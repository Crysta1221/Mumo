use std::{
    fs,
    io::{self, Read},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Instant,
};

use super::cli::CliProcess;
use super::{MAX_WAV_BYTES, POLL_INTERVAL, SYNTHESIS_TIMEOUT};

pub(super) fn temp_directory() -> Result<tempfile::TempDir, String> {
    tempfile::Builder::new()
        .prefix("mumo-tts-")
        .tempdir()
        .map_err(|_| "読み上げ用の一時フォルダーを作成できませんでした。".into())
}

pub(super) fn bounded_file(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file is too large",
        ));
    }
    Ok(bytes)
}

pub(super) fn synthesize_wav(
    mut command: Command,
    output: &Path,
    label: &str,
    wait_for_file: bool,
    cancelled: &AtomicBool,
) -> Result<Option<Vec<u8>>, String> {
    let mut process = CliProcess(
        command
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| format!("{label} の起動に失敗しました。"))?,
    );
    let deadline = Instant::now() + SYNTHESIS_TIMEOUT;
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Ok(None);
        }
        let status = process
            .0
            .try_wait()
            .map_err(|_| format!("{label} の合成状態を確認できませんでした。"))?;
        if status.is_some_and(|status| !status.success()) {
            return Err(format!(
                "{label} で音声を合成できませんでした。製品の認証と音声設定を確認してください。"
            ));
        }
        if wait_for_file || status.is_some() {
            match completed_wave(output) {
                Ok(Some(audio)) => return Ok(Some(audio)),
                Ok(None) if status.is_none() => {}
                _ => {
                    return Err(format!(
                        "{label} から有効な WAV 音声を取得できませんでした。"
                    ));
                }
            }
        }
        if Instant::now() >= deadline {
            return Err(format!("{label} の音声合成が時間内に終わりませんでした。"));
        }
        thread::sleep(POLL_INTERVAL);
    }
}

pub(super) fn completed_wave(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
            ) || error.raw_os_error() == Some(32) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let mut header = [0; 12];
    if let Err(error) = file.read_exact(&mut header) {
        return if error.kind() == io::ErrorKind::UnexpectedEof {
            Ok(None)
        } else {
            Err(error)
        };
    }
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Ok(None);
    }
    let size = u32::from_le_bytes(header[4..8].try_into().expect("fixed RIFF header")) as u64 + 8;
    if size > MAX_WAV_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "wave is too large",
        ));
    }
    if size <= 44 || file.metadata()?.len() < size {
        return Ok(None);
    }
    let mut audio = Vec::from(header);
    file.take(size - header.len() as u64)
        .read_to_end(&mut audio)?;
    Ok((audio.len() as u64 == size).then_some(audio))
}

pub(super) fn speech_chunks(mut text: &str, limit: usize) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let mut units = 0;
        let mut punctuation = None;
        let mut whitespace = None;
        let mut end = text.len();
        for (index, character) in text.char_indices() {
            units += character.len_utf16();
            if units > limit {
                end = punctuation.or(whitespace).unwrap_or(index);
                break;
            }
            let boundary = index + character.len_utf8();
            if matches!(character, '\n' | '。' | '！' | '？' | '!' | '?' | '.') {
                punctuation = Some(boundary);
            } else if character.is_whitespace() {
                whitespace = Some(boundary);
            }
        }
        let (head, rest) = text.split_at(end);
        text = rest;
        Some(head)
    })
}
