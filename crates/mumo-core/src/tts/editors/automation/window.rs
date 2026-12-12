use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM},
        System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
        },
    },
    core::{BOOL, PWSTR},
};

use crate::tts::Connection;
use crate::tts::editors::cli::executable_named;
use crate::tts::engine::Engine;

use super::CONNECTION_ERROR;
use super::controls::unique;

pub(super) fn editor_window(connection: &Connection) -> Result<HWND, String> {
    let mut windows = Vec::<HWND>::new();
    unsafe {
        EnumWindows(
            Some(collect_visible_window),
            LPARAM(&mut windows as *mut _ as isize),
        )
    }
    .map_err(|_| CONNECTION_ERROR.to_string())?;
    unique(windows.into_iter().filter(|window| {
        let mut name = [0u16; 256];
        let length = unsafe { GetWindowTextW(*window, &mut name) };
        if length <= 0 {
            return false;
        }
        let title = String::from_utf16_lossy(&name[..length as usize]);
        if !title_matches(connection.kind, &title) {
            return false;
        }
        let Some(image) = process_image(*window) else {
            return false;
        };
        let configured = connection
            .executable
            .as_deref()
            .filter(|value| !value.is_empty());
        match configured {
            Some(path) => path_matches(&image, Path::new(path)),
            None => image_matches(connection.kind, &image),
        }
    }))
    .ok_or_else(|| CONNECTION_ERROR.into())
}

unsafe extern "system" fn collect_visible_window(window: HWND, list: LPARAM) -> BOOL {
    if unsafe { IsWindowVisible(window) }.as_bool() {
        // EnumWindows invokes its callback before the caller's vector is dropped.
        unsafe { (&mut *(list.0 as *mut Vec<HWND>)).push(window) };
    }
    true.into()
}

pub(super) fn title_matches(kind: Engine, title: &str) -> bool {
    let title = title.trim_end_matches('*').trim();
    match kind {
        Engine::Voiceroid2 => matches!(title, "VOICEROID2" | "VOICEROID2 Editor"),
        Engine::VoiceroidEx => {
            title.starts_with("VOICEROID＋ ") || title.starts_with("VOICEROID+ ")
        }
        Engine::Gynoid => matches!(
            title,
            "ガイノイドTalk"
                | "ガイノイドTalk Editor"
                | "GynoidTalk"
                | "GynoidTalk Editor"
                | "ガイノイド Talk"
        ),
        Engine::Aitalk3 => matches!(
            ai_title(title).as_str(),
            "かんたん!aitalk3" | "かんたん!aitalk3関西風"
        ),
        Engine::Aitalk5 => ai_title(title) == "かんたん!aitalk5",
        _ => false,
    }
}

fn ai_title(title: &str) -> String {
    title
        .replace([' ', '　'], "")
        .replace('！', "!")
        .replace('®', "")
        .to_ascii_lowercase()
}

fn image_matches(kind: Engine, image: &Path) -> bool {
    match kind {
        Engine::Voiceroid2 => executable_named(image, "VoiceroidEditor.exe"),
        Engine::VoiceroidEx => executable_named(image, "VOICEROID.exe"),
        Engine::Gynoid => executable_named(image, "GynoidTalkEditor.exe"),
        Engine::Aitalk3 | Engine::Aitalk5 => image
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                let name = name.to_ascii_lowercase();
                name.ends_with(".exe")
                    && (name.starts_with("aitalk") || name == "ai.talk.editor.exe")
            }),
        _ => false,
    }
}

fn path_matches(image: &Path, configured: &Path) -> bool {
    match (
        std::fs::canonicalize(image),
        std::fs::canonicalize(configured),
    ) {
        (Ok(image), Ok(configured)) => image
            .as_os_str()
            .eq_ignore_ascii_case(configured.as_os_str()),
        _ => false,
    }
}

pub(super) fn window_process(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

fn process_image(window: HWND) -> Option<PathBuf> {
    let pid = window_process(window);
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buffer = vec![0u16; 32_768];
    let mut length = buffer.len() as u32;
    let result = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    };
    let _ = unsafe { CloseHandle(process) };
    result
        .ok()
        .map(|_| PathBuf::from(OsString::from_wide(&buffer[..length as usize])))
}
