#![cfg(windows)]

mod dispatch;

use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use dispatch::{Apartment, Dispatch, Value};
use serde::{Deserialize, Serialize};
use windows::Win32::Globalization::LCIDToLocaleName;

const AIVOICE: &str = "A.I.VOICE";
const SAPI: &str = "SAPI5";
const AIVOICE_PROG_ID: &str = "AI.Talk.Editor.Api.TtsControl";
const MAX_ENGINE_TIME: Duration = Duration::from_secs(180);
static EDITOR_USE: Mutex<()> = Mutex::new(());

#[derive(Debug, Deserialize, Serialize)]
pub struct Voice {
    pub id: String,
    pub label: String,
    pub language: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WorkerRequest {
    Voices {
        kind: String,
    },
    Wave {
        kind: String,
        voice_id: String,
        text: String,
        rate: f32,
        output: PathBuf,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum WorkerReply {
    Voices { voices: Vec<Voice> },
    Wave,
    Error { message: String },
}

pub fn list_voices(kind: &str) -> Result<Vec<Voice>, String> {
    let _apartment = Apartment::enter()?;
    match kind {
        "sapi" => sapi_voices(),
        "cevio_ai" | "cevio_cs" => cevio_voices(kind),
        "aivoice" => {
            let _session = editor_lock()?;
            let editor = AivoiceEditor::connect()?;
            Ok(editor
                .0
                .get("VoicePresetNames")?
                .string_array()?
                .into_iter()
                .map(|name| named_voice(name, Some("ja")))
                .collect())
        }
        _ => Err("対応していない音声エンジンです。".into()),
    }
}

pub fn synthesize(
    kind: &str,
    voice_id: &str,
    text: &str,
    rate: f32,
    output: &Path,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    if cancelled.load(Ordering::Acquire) {
        return Ok(());
    }
    let _apartment = Apartment::enter()?;
    let path = output
        .to_str()
        .ok_or("音声の一時ファイルを作成できません。")?;
    match kind {
        "sapi" => sapi_synthesize(voice_id, text, rate, path, cancelled),
        "cevio_ai" | "cevio_cs" => {
            let talker = cevio_talker(kind)?;
            if cancelled.load(Ordering::Acquire) {
                return Ok(());
            }
            talker.set("Cast", Value::text(voice_id)?)?;
            if talker
                .call(
                    "OutputWaveToFile",
                    vec![Value::text(text)?, Value::text(path)?],
                )?
                .int()?
                == 0
            {
                return Err("CeVIO で WAV を作成できませんでした。トークボイスと連携設定を確認してください。".into());
            }
            Ok(())
        }
        _ => Err("対応していない音声エンジンです。".into()),
    }
}

fn named_voice(id: String, language: Option<&str>) -> Voice {
    Voice {
        label: id.clone(),
        id,
        language: language.map(str::to_owned),
    }
}

fn sapi_voice() -> Result<Dispatch, String> {
    Dispatch::new("SAPI.SpVoice", SAPI)
}

fn sapi_tokens(voice: &Dispatch) -> Result<Dispatch, String> {
    voice
        .call("GetVoices", vec![Value::text("")?, Value::text("")?])?
        .dispatch()
}

fn sapi_voices() -> Result<Vec<Voice>, String> {
    let tokens = sapi_tokens(&sapi_voice()?)?;
    (0..tokens.get("Count")?.int()?)
        .map(|index| {
            let token = tokens.call("Item", vec![index.into()])?.dispatch()?;
            Ok(Voice {
                id: token.get("Id")?.string()?,
                label: token.call("GetDescription", vec![0.into()])?.string()?,
                language: token
                    .call("GetAttribute", vec![Value::text("Language")?])
                    .ok()
                    .and_then(|value| value.string().ok())
                    .and_then(|value| sapi_language(&value)),
            })
        })
        .collect()
}

fn sapi_language(lcids: &str) -> Option<String> {
    lcids.split(';').find_map(|lcid| {
        let id = u32::from_str_radix(lcid.trim(), 16).ok()?;
        let mut locale = [0u16; 85];
        let len = unsafe { LCIDToLocaleName(id, Some(&mut locale), 0) };
        (len > 1).then(|| String::from_utf16_lossy(&locale[..len as usize - 1]))
    })
}

fn sapi_synthesize(
    voice_id: &str,
    text: &str,
    rate: f32,
    path: &str,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    const ASYNC: i32 = 1;
    const PURGE: i32 = 2;
    const PLAIN_TEXT: i32 = 16;
    const CREATE_FOR_WRITE: i32 = 3;

    let voice = sapi_voice()?;
    let tokens = sapi_tokens(&voice)?;
    let mut selected = None;
    for index in 0..tokens.get("Count")?.int()? {
        let token = tokens.call("Item", vec![index.into()])?.dispatch()?;
        if token.get("Id")?.string()?.eq_ignore_ascii_case(voice_id) {
            selected = Some(token);
            break;
        }
    }
    let selected = selected.ok_or("指定された SAPI5 音声が見つかりません。")?;
    voice.set("Voice", (&selected).into())?;
    let sapi_rate = ((rate.clamp(0.5, 2.0).ln() / 1.1_f32.ln()).round() as i32).clamp(-10, 10);
    voice.set("Rate", sapi_rate.into())?;
    let stream = Dispatch::new("SAPI.SpFileStream", SAPI)?;
    stream.call(
        "Open",
        vec![Value::text(path)?, CREATE_FOR_WRITE.into(), false.into()],
    )?;
    voice.set("AudioOutputStream", (&stream).into())?;
    voice.call(
        "Speak",
        vec![Value::text(text)?, (ASYNC | PLAIN_TEXT).into()],
    )?;
    let start = Instant::now();
    loop {
        if cancelled.load(Ordering::Acquire) || start.elapsed() >= MAX_ENGINE_TIME {
            voice.call(
                "Speak",
                vec![Value::text("")?, (ASYNC | PURGE | PLAIN_TEXT).into()],
            )?;
            voice.call("WaitUntilDone", vec![2000.into()])?;
            stream.call("Close", vec![])?;
            return if cancelled.load(Ordering::Acquire) {
                Ok(())
            } else {
                Err("SAPI5 の音声生成がタイムアウトしました。".into())
            };
        }
        if voice.call("WaitUntilDone", vec![40.into()])?.int()? != 0 {
            break;
        }
    }
    stream.call("Close", vec![])?;
    Ok(())
}

fn cevio_talker(kind: &str) -> Result<Dispatch, String> {
    let (product, ids) = if kind == "cevio_ai" {
        (
            "CeVIO AI",
            [
                (
                    "CeVIO.Talk.RemoteService2.ServiceControl2V40",
                    "CeVIO.Talk.RemoteService2.Talker2V40",
                ),
                (
                    "CeVIO.Talk.RemoteService2.ServiceControl2",
                    "CeVIO.Talk.RemoteService2.Talker2",
                ),
            ],
        )
    } else {
        (
            "CeVIO Creative Studio",
            [
                (
                    "CeVIO.Talk.RemoteService.ServiceControlV40",
                    "CeVIO.Talk.RemoteService.TalkerV40",
                ),
                (
                    "CeVIO.Talk.RemoteService.ServiceControl",
                    "CeVIO.Talk.RemoteService.Talker",
                ),
            ],
        )
    };
    // Creative Studio introduced the V40 aliases during the 6.1 release series.
    let [
        (current_service, current_talker),
        (legacy_service, legacy_talker),
    ] = ids;
    let (service, talker_id) = Dispatch::new(current_service, product)
        .map(|service| (service, current_talker))
        .or_else(|_| {
            Dispatch::new(legacy_service, product).map(|service| (service, legacy_talker))
        })?;
    let started = service.call("StartHost", vec![false.into()])?.int()?;
    if started != 0 {
        return Err(format!("{product} を起動できませんでした（{started}）。"));
    }
    Dispatch::new(talker_id, product)
}

fn cevio_voices(kind: &str) -> Result<Vec<Voice>, String> {
    let talker = cevio_talker(kind)?;
    let casts = talker.get("AvailableCasts")?.dispatch()?;
    (0..casts.get("Length")?.int()?)
        .map(|index| {
            let name = casts.call("At", vec![index.into()])?.string()?;
            // CeVIO also sells English casts; the COM API does not identify their language.
            Ok(named_voice(name, None))
        })
        .collect()
}

fn editor_lock() -> Result<std::sync::MutexGuard<'static, ()>, String> {
    EDITOR_USE
        .try_lock()
        .map_err(|_| "A.I.VOICE は別の要求を処理しています。".into())
}

struct AivoiceEditor(Dispatch);

impl AivoiceEditor {
    fn connect() -> Result<Self, String> {
        const NOT_RUNNING: i32 = 0;
        const NOT_CONNECTED: i32 = 1;
        let dispatch = Dispatch::new(AIVOICE_PROG_ID, AIVOICE)?;
        let hosts = dispatch
            .call("GetAvailableHostNames", vec![])?
            .string_array()?;
        let host = hosts.first().ok_or("A.I.VOICE Editor が見つかりません。")?;
        dispatch.call("Initialize", vec![Value::text(host)?])?;
        match dispatch.get("Status")?.int()? {
            NOT_RUNNING => return Err("A.I.VOICE Editor を起動してからお試しください。".into()),
            NOT_CONNECTED => {
                dispatch.call("Connect", vec![])?;
            }
            _ => {}
        }
        Ok(Self(dispatch))
    }
}

impl Drop for AivoiceEditor {
    fn drop(&mut self) {
        let _ = self.0.call("Disconnect", vec![]);
    }
}

struct AivoiceDraft<'a> {
    control: &'a Dispatch,
    text: String,
    selection_start: i32,
    selection_length: i32,
    preset: String,
    inserted: Option<String>,
    selected: Option<String>,
}

impl<'a> AivoiceDraft<'a> {
    fn capture(control: &'a Dispatch) -> Result<Self, String> {
        Ok(Self {
            text: control.get("Text")?.string()?,
            selection_start: control.get("TextSelectionStart")?.int()?,
            selection_length: control.get("TextSelectionLength")?.int()?,
            preset: control.get("CurrentVoicePresetName")?.string()?,
            control,
            inserted: None,
            selected: None,
        })
    }

    fn restore(&mut self) -> Result<(), String> {
        let draft_result = self.restore_text();
        let preset_result = self.restore_preset();
        draft_result.and(preset_result)
    }

    fn restore_preset(&mut self) -> Result<(), String> {
        if let Some(preset) = self.selected.take()
            && self.control.get("CurrentVoicePresetName")?.string()? == preset
        {
            self.control
                .set("CurrentVoicePresetName", Value::text(&self.preset)?)?;
        }
        Ok(())
    }

    fn restore_text(&mut self) -> Result<(), String> {
        if let Some(text) = self.inserted.take()
            && self.control.get("TextEditMode")?.int()? == 0
            && self.control.get("Text")?.string()?.replace("\r\n", "\n") == text
        {
            self.control.set("Text", Value::text(&self.text)?)?;
            self.control
                .set("TextSelectionStart", self.selection_start.into())?;
            self.control
                .set("TextSelectionLength", self.selection_length.into())?;
        }
        Ok(())
    }
}

impl Drop for AivoiceDraft<'_> {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

pub fn speak_aivoice(
    voice_id: &str,
    text: &str,
    cancelled: &AtomicBool,
    started: &dyn Fn(),
) -> Result<(), String> {
    const IDLE: i32 = 2;
    const BUSY: i32 = 3;
    const TEXT_MODE: i32 = 0;
    let _session = editor_lock()?;
    let _apartment = Apartment::enter()?;
    let editor = AivoiceEditor::connect()?;
    let control = &editor.0;
    if control.get("Status")?.int()? != IDLE {
        return Err(
            "A.I.VOICE Editor が使用中です。再生や書き出しが終わってからお試しください。".into(),
        );
    }
    if control.get("TextEditMode")?.int()? != TEXT_MODE {
        return Err("A.I.VOICE Editor をテキスト形式に切り替えてください。".into());
    }
    if cancelled.load(Ordering::Acquire) {
        return Ok(());
    }

    let mut draft = AivoiceDraft::capture(control)?;
    if voice_id != draft.preset {
        let preset = Value::text(voice_id)?;
        draft.selected = Some(voice_id.to_owned());
        control.set("CurrentVoicePresetName", preset)?;
    }
    let input = Value::text(text)?;
    // The editor can normalize newlines on assignment.
    draft.inserted = Some(text.replace("\r\n", "\n"));
    control.set("Text", input)?;
    control.set("TextSelectionStart", 0.into())?;
    control.set("TextSelectionLength", 0.into())?;
    if cancelled.load(Ordering::Acquire) {
        return draft.restore();
    }
    let current_text = control.get("Text")?.string()?.replace("\r\n", "\n");
    if draft.inserted.as_deref() != Some(&current_text) {
        return Err("A.I.VOICE Editor の原稿が変更されたため、読み上げを中止しました。".into());
    }
    control.call("Play", vec![])?;
    started();

    let start = Instant::now();
    let mut observed_busy = false;
    loop {
        if cancelled.load(Ordering::Acquire) || start.elapsed() >= MAX_ENGINE_TIME {
            control.call("Stop", vec![])?;
            let stop_time = Instant::now();
            while control.get("Status")?.int()? == BUSY
                && stop_time.elapsed() < Duration::from_secs(2)
            {
                thread::sleep(Duration::from_millis(40));
            }
            if !cancelled.load(Ordering::Acquire) {
                return Err("A.I.VOICE の再生がタイムアウトしました。".into());
            }
            break;
        }
        let status = control.get("Status")?.int()?;
        match status {
            BUSY => observed_busy = true,
            IDLE if observed_busy || start.elapsed() >= Duration::from_millis(400) => break,
            IDLE => {}
            _ => return Err("A.I.VOICE Editor との接続が切れました。".into()),
        }
        thread::sleep(Duration::from_millis(40));
    }
    draft.restore()
}
