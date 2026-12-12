use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use mumo_tts_com::{self as engines, WorkerReply, WorkerRequest};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use super::engine::Engine;
use super::{Connection, Request, Voice};

const WORKER_PREFIX: &str = "x86:";
const WORKER_FILENAME: &str = "mumo-tts-com-x86.exe";
const MAX_WAV_BYTES: u64 = 64 * 1024 * 1024;
const MAX_REPLY_BYTES: u64 = 1024 * 1024;
const WORKER_TIMEOUT: Duration = Duration::from_secs(190);

pub(super) fn list_voices(connection: &Connection) -> Result<Vec<Voice>, String> {
    let kind = connection.kind;
    let native = engines::list_voices(kind.as_str());
    if !cfg!(target_pointer_width = "64") || !matches!(kind, Engine::Sapi | Engine::CevioCs) {
        return native.map(|voices| voices.into_iter().map(to_voice).collect());
    }

    let use_worker =
        kind == Engine::Sapi || !native.as_ref().is_ok_and(|voices| !voices.is_empty());
    if !use_worker || worker_path().is_none() {
        return native.map(|voices| voices.into_iter().map(to_voice).collect());
    }

    let request = WorkerRequest::Voices {
        kind: kind.as_str().to_owned(),
    };
    let result = run_worker(&request, &AtomicBool::new(false)).and_then(|reply| match reply {
        Some(WorkerReply::Voices { voices }) => Ok(voices),
        _ => Err("32ビット音声の一覧を取得できませんでした。".into()),
    });

    let voices = match (native, result) {
        (Ok(mut native), Ok(worker)) => {
            append_worker_voices(&mut native, worker);
            native
        }
        (Ok(native), Err(_)) if !native.is_empty() => native,
        (_, Ok(worker)) => {
            let mut voices = Vec::new();
            append_worker_voices(&mut voices, worker);
            voices
        }
        (Err(native), Err(worker)) => return Err(format!("{native}（32ビット側: {worker}）")),
        (_, Err(worker)) => return Err(worker),
    };
    Ok(voices.into_iter().map(to_voice).collect())
}

fn to_voice(voice: engines::Voice) -> Voice {
    Voice {
        id: voice.id,
        label: voice.label,
        language: voice.language,
    }
}

fn append_worker_voices(native: &mut Vec<engines::Voice>, worker: Vec<engines::Voice>) {
    for mut voice in worker {
        if native
            .iter()
            .any(|item| item.id.eq_ignore_ascii_case(&voice.id))
        {
            continue;
        }
        voice.id.insert_str(0, WORKER_PREFIX);
        voice.label.push_str(" (32ビット)");
        native.push(voice);
    }
}

pub(super) fn speak(
    request: &Request,
    cancelled: &AtomicBool,
    play: &mut dyn FnMut(Vec<u8>, f32) -> Result<(), String>,
    started: &dyn Fn(),
) -> Result<(), String> {
    let kind = request.connection.kind;
    if kind == Engine::Aivoice {
        return engines::speak_aivoice(&request.voice_id, &request.text, cancelled, started);
    }

    let dir = tempfile::tempdir().map_err(|_| "音声用の一時フォルダーを作成できませんでした。")?;
    let output = dir.path().join("speech.wav");
    if let Some(voice_id) = request.voice_id.strip_prefix(WORKER_PREFIX) {
        worker_synthesize(request, voice_id, &output, cancelled)?;
    } else {
        let native = engines::synthesize(
            kind.as_str(),
            &request.voice_id,
            &request.text,
            request.rate,
            &output,
            cancelled,
        );
        if let Err(error) = native {
            if kind != Engine::Sapi || worker_path().is_none() || cancelled.load(Ordering::Acquire)
            {
                return Err(error);
            }
            // Some third-party engines register the same token in both registry views.
            // The 32-bit registration can still work when the 64-bit component is missing.
            if worker_synthesize(request, &request.voice_id, &output, cancelled).is_err() {
                return Err(error);
            }
        }
    }

    if cancelled.load(Ordering::Acquire) {
        return Ok(());
    }
    let file = File::open(output).map_err(|_| "音声エンジンの WAV を読み込めませんでした。")?;
    let mut audio = Vec::new();
    file.take(MAX_WAV_BYTES + 1)
        .read_to_end(&mut audio)
        .map_err(|_| "音声エンジンの WAV を読み込めませんでした。")?;
    if audio.len() as u64 > MAX_WAV_BYTES {
        return Err("音声のサイズが上限を超えました。短い文章でお試しください。".into());
    }
    let speed = if kind == Engine::Sapi {
        1.0
    } else {
        request.rate
    };
    play(audio, speed)
}

fn worker_synthesize(
    request: &Request,
    voice_id: &str,
    output: &Path,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    let call = WorkerRequest::Wave {
        kind: request.connection.kind.as_str().to_owned(),
        voice_id: voice_id.to_owned(),
        text: request.text.clone(),
        rate: request.rate,
        output: output.to_owned(),
    };
    match run_worker(&call, cancelled)? {
        Some(WorkerReply::Wave) | None => Ok(()),
        _ => Err("32ビット音声の合成に失敗しました。".into()),
    }
}

fn worker_path() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let root = executable.parent()?;
    let bundled = [
        root.join(WORKER_FILENAME),
        root.join("tts").join(WORKER_FILENAME),
        root.join("resources").join("tts").join(WORKER_FILENAME),
    ];
    if let Some(path) = bundled.into_iter().find(|path| path.is_file()) {
        return Some(path);
    }
    if !cfg!(debug_assertions) {
        return None;
    }
    let dev = root.parent()?.join("i686-pc-windows-msvc");
    ["debug", "release"]
        .into_iter()
        .map(|profile| dev.join(profile).join("mumo-tts-com.exe"))
        .find(|path| path.is_file())
}

fn run_worker(
    request: &WorkerRequest,
    cancelled: &AtomicBool,
) -> Result<Option<WorkerReply>, String> {
    if cancelled.load(Ordering::Acquire) {
        return Ok(None);
    }
    let path = worker_path().ok_or("32ビット音声用の補助プログラムが見つかりません。")?;
    // A vendor COM server can inherit stdout when it launches an editor. A file keeps
    // the reply independent of whether that editor closes the inherited handle.
    let output_error = |_| "32ビット音声用の応答を読み取れませんでした。";
    let mut output = tempfile::tempfile().map_err(output_error)?;
    let child_stdout = output.try_clone().map_err(output_error)?;
    let mut child = Command::new(path)
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::from(child_stdout))
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "32ビット音声用の補助プログラムを起動できませんでした。")?;
    let result: Result<Option<()>, String> = (|| {
        let input = child.stdin.take().expect("piped stdin");
        serde_json::to_writer(input, request)
            .map_err(|_| "32ビット音声用の要求を送信できませんでした。")?;
        let started = Instant::now();
        loop {
            if cancelled.load(Ordering::Acquire) {
                return Ok(None);
            }
            if started.elapsed() >= WORKER_TIMEOUT {
                return Err("32ビット音声の処理がタイムアウトしました。".into());
            }
            if let Some(status) = child
                .try_wait()
                .map_err(|_| "32ビット音声用の補助プログラムを待機できませんでした。")?
            {
                return if status.success() {
                    Ok(Some(()))
                } else {
                    Err("32ビット音声用の補助プログラムが異常終了しました。".into())
                };
            }
            thread::sleep(Duration::from_millis(30));
        }
    })();
    if !matches!(result, Ok(Some(()))) {
        let _ = child.kill();
    }
    let _ = child.wait();
    if result?.is_none() {
        return Ok(None);
    }
    output.seek(SeekFrom::Start(0)).map_err(output_error)?;
    let mut bytes = Vec::new();
    output
        .take(MAX_REPLY_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(output_error)?;
    if bytes.len() as u64 > MAX_REPLY_BYTES {
        return Err("32ビット音声用の応答が上限を超えました。".into());
    }
    match serde_json::from_slice(&bytes)
        .map_err(|_| "32ビット音声用の応答を読み取れませんでした。")?
    {
        WorkerReply::Error { message } => Err(message),
        reply => Ok(Some(reply)),
    }
}
