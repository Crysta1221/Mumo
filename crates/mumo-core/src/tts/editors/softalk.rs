use std::sync::atomic::AtomicBool;

use windows::Win32::{
    Foundation::{CloseHandle, ERROR_NO_MORE_FILES},
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    },
};

use crate::tts::Request;

use super::cli::{cli_path, command_for};
use super::wav::{synthesize_wav, temp_directory};

pub(super) fn speak_softalk(
    request: &Request,
    cancelled: &AtomicBool,
    play: &mut dyn FnMut(Vec<u8>, f32) -> Result<(), String>,
) -> Result<(), String> {
    let executable = cli_path(&request.connection)?;
    if softalk_running()? {
        return Err("実行中の SofTalk を終了してから、読み上げをお試しください。".into());
    }
    let directory = temp_directory()?;
    let output = directory.path().join("output.wav");
    let mut record = std::ffi::OsString::from("/R:");
    record.push(&output);
    let mut command = command_for(&executable);
    // SofTalk treats any arguments after /W as part of the speech text.
    command
        .arg("/X:1")
        .arg(record)
        .arg(format!("/W:{}", request.text));
    if let Some(audio) = synthesize_wav(command, &output, "SofTalk", true, cancelled)? {
        play(audio, request.rate)?;
    }
    Ok(())
}

fn softalk_running() -> Result<bool, String> {
    let error = || "実行中の SofTalk を確認できませんでした。".to_string();
    let snapshot =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(|_| error())?;
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut status = unsafe { Process32FirstW(snapshot, &mut entry) };
    let mut found = false;
    while status.is_ok() {
        let end = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        if String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case("SofTalk.exe") {
            found = true;
            break;
        }
        status = unsafe { Process32NextW(snapshot, &mut entry) };
    }
    let _ = unsafe { CloseHandle(snapshot) };
    if status.is_err_and(|e| e.code() != ERROR_NO_MORE_FILES.to_hresult()) {
        return Err(error());
    }
    Ok(found)
}
