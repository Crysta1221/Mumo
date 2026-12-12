#[cfg(windows)]
fn main() {
    use std::{io, sync::atomic::AtomicBool};

    use mumo_tts_com::{WorkerReply, WorkerRequest, list_voices, synthesize};

    let result = match serde_json::from_reader(io::stdin().lock()) {
        Ok(WorkerRequest::Voices { kind }) => {
            list_voices(&kind).map(|voices| WorkerReply::Voices { voices })
        }
        Ok(WorkerRequest::Wave {
            kind,
            voice_id,
            text,
            rate,
            output,
        }) => synthesize(
            &kind,
            &voice_id,
            &text,
            rate,
            &output,
            &AtomicBool::new(false),
        )
        .map(|()| WorkerReply::Wave),
        Err(_) => Err("音声補助プログラムに送った要求が無効です。".into()),
    };
    let response = result.unwrap_or_else(|message| WorkerReply::Error { message });
    if serde_json::to_writer(io::stdout().lock(), &response).is_err() {
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {}
