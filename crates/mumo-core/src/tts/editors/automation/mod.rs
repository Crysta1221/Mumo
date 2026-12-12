mod controls;
mod uia;
mod window;

use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use crate::tts::editors::POLL_INTERVAL;
use crate::tts::{Connection, Request};

use controls::{Controls, controls};
use uia::ComApartment;

pub(super) const CONNECTION_ERROR: &str = "読み上げソフトの編集ウィンドウを一つ開いてください。";
pub(super) const CONTROLS_ERROR: &str =
    "読み上げソフトの入力欄・再生・停止を特定できません。編集中のダイアログを閉じてください。";
pub(super) const AUTOMATION_ERROR: &str = "読み上げソフトを操作できませんでした。";
pub(super) const RESTORE_ERROR: &str = "読み上げソフトの元の原稿を復元できませんでした。";
const START_TIMEOUT: Duration = Duration::from_secs(3);
pub(super) const STOP_TIMEOUT: Duration = Duration::from_secs(3);
const SPEECH_TIMEOUT: Duration = Duration::from_secs(600);

pub(super) const PLAY: &[&str] = &["再生", "読み上げ", "読み上げ再生", "Play"];
pub(super) const STOP: &[&str] = &["停止", "再生停止", "再生を停止", "Stop"];
pub(super) const HEAD: &[&str] = &["先頭", "先頭へ", "テキストの先頭へ", "Go to start"];
pub(super) const TAIL: &[&str] = &["末尾", "末尾へ", "テキストの末尾へ", "Go to end"];
pub(super) const SAVE: &[&str] = &[
    "音声保存",
    "音声保存する",
    "音声ファイルの保存",
    "音声ファイルを保存",
    "Save Audio",
];
pub(super) const LENGTH: &[&str] = &[
    "再生時間",
    "再生時間計測",
    "再生時間を計測",
    "Playback time",
];

pub(super) fn check(connection: &Connection) -> Result<(), String> {
    let _com = ComApartment::start()?;
    controls(connection)?;
    Ok(())
}

pub(super) fn speak(
    request: &Request,
    cancelled: &AtomicBool,
    started: &dyn Fn(),
) -> Result<(), String> {
    let _com = ComApartment::start()?;
    let controls = controls(&request.connection)?;
    let original = controls.read_text()?;
    if controls.busy()? && (!original.trim().is_empty() || controls.stop.enabled()?) {
        return Err("読み上げソフトで再生中の音声を停止してください。".into());
    }
    if cancelled.load(Ordering::Acquire) {
        return Ok(());
    }
    if request.text.contains('\0') {
        return Err("読み上げ原稿に、入力できない文字が含まれています。".into());
    }
    if !same_text(&controls.read_text()?, &original) {
        return Err("読み上げソフトの原稿が変更されました。もう一度お試しください。".into());
    }
    let result = controls
        .set_text(&request.text)
        .and_then(|_| run_playback(&controls, &request.text, cancelled, started));
    let restoration = controls.restore_text(&request.text, &original);
    // A restoration error is actionable even when the editor could not play.
    restoration.and(result)
}

fn run_playback(
    controls: &Controls,
    requested: &str,
    cancelled: &AtomicBool,
    started: &dyn Fn(),
) -> Result<(), String> {
    if cancelled.load(Ordering::Acquire) {
        return Ok(());
    }
    if !same_text(&controls.read_text()?, requested) {
        return Err("読み上げソフトに原稿を入力できませんでした。".into());
    }
    wait_until(START_TIMEOUT, || {
        Ok(cancelled.load(Ordering::Acquire) || !controls.busy()?)
    })?
    .then_some(())
    .ok_or(AUTOMATION_ERROR)?;
    if cancelled.load(Ordering::Acquire) {
        return Ok(());
    }
    controls.move_to_start()?;
    if cancelled.load(Ordering::Acquire) {
        return Ok(());
    }
    if !same_text(&controls.read_text()?, requested) {
        return Err("読み上げソフトの原稿が変更されました。もう一度お試しください。".into());
    }
    controls.play.invoke()?;
    let observed_start = wait_until(START_TIMEOUT, || {
        Ok(cancelled.load(Ordering::Acquire) || controls.busy()?)
    });
    if cancelled.load(Ordering::Acquire) {
        return controls.stop_playback();
    }
    match observed_start {
        Ok(true) => {}
        Ok(false) => return Err("読み上げソフトの再生開始を確認できませんでした。".into()),
        Err(error) => {
            let _ = controls.stop_playback();
            return Err(error);
        }
    }
    started();
    let playback = wait_until(SPEECH_TIMEOUT, || {
        Ok(cancelled.load(Ordering::Acquire) || !controls.busy()?)
    });
    if cancelled.load(Ordering::Acquire) {
        return controls.stop_playback();
    }
    match playback {
        Ok(true) => Ok(()),
        other => {
            controls.stop_playback()?;
            other.and(Err(
                "読み上げソフトの再生終了を時間内に確認できませんでした。".into(),
            ))
        }
    }
}

pub(super) fn wait_until(
    timeout: Duration,
    mut ready: impl FnMut() -> Result<bool, String>,
) -> Result<bool, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if ready()? {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        thread::sleep(POLL_INTERVAL);
    }
}

pub(super) fn same_text(first: &str, second: &str) -> bool {
    first == second || first.replace("\r\n", "\n") == second.replace("\r\n", "\n")
}

#[cfg(test)]
mod tests {
    use super::controls::unique;
    use super::uia::matched_label;
    use super::window::title_matches;
    use super::*;
    use crate::tts::engine::Engine;

    #[test]
    fn only_unambiguous_product_titles_are_selected() {
        assert!(title_matches(Engine::Voiceroid2, "VOICEROID2*"));
        assert!(title_matches(
            Engine::VoiceroidEx,
            "VOICEROID＋ 京町セイカ EX"
        ));
        assert!(title_matches(
            Engine::Aitalk3,
            "かんたん！ AITalk 3 関西風*"
        ));
        assert!(!title_matches(Engine::Aitalk3, "かんたん！ AITalk 5"));
        assert!(!title_matches(
            Engine::Voiceroid2,
            "VOICEROID2 - Microsoft Edge"
        ));
        assert!(unique([1].into_iter()).is_some());
        assert!(unique([1, 2].into_iter()).is_none());
    }

    #[test]
    fn only_caption_shortcut_suffixes_are_ignored() {
        assert!(matched_label("停止（F6）", STOP));
        assert!(!matched_label("再生時間計測", PLAY));
        assert!(same_text("a\r\nb", "a\nb"));
        assert!(!same_text("a\r\nB", "a\nb"));
    }
}
