//! Snapshot screen-translation subsystem: Win32 selection, GDI capture, local OCR, and overlay HUD.

use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicIsize, Ordering},
};

use crate::paths::AppPaths;
use tokio::{runtime::Handle, sync::mpsc};

#[cfg(windows)]
use state::WindowAnchor;
use state::{Region, SnapshotHudError, SnapshotHudState, SnapshotState, SnapshotSyncConfig};
use translation::run_translate_task;

pub(crate) mod hotkey;
#[cfg(windows)]
pub use hotkey::HotkeyRecording;
mod idle_cache;
pub(crate) mod inpaint;
pub mod models;
pub(crate) mod ocr;
pub(crate) mod overlay;
pub(crate) mod patch;
pub(crate) mod screen;
pub(crate) mod select;
pub mod state;
#[cfg(windows)]
mod surface;
pub(crate) mod track;
mod translation;
pub(crate) mod uia;
#[cfg(windows)]
mod win32;

pub enum UiEvent {
    MainThread(Box<dyn FnOnce() + Send>),
    ShowSelection {
        state: SnapshotHudState,
        preserve_position: bool,
    },
    ShowRegion {
        region: Region,
        state: SnapshotHudState,
    },
    Visible(bool),
    Close,
    Collapse,
    CopySelectedText(String),
    Updated(SnapshotHudState),
    ModelSelected(String),
    ShortcutUnavailable(String),
    SetupRequired {
        missing_ocr: bool,
        missing_model: bool,
    },
}

#[derive(Clone)]
pub struct Snapshot {
    inner: Arc<Inner>,
}

struct Inner {
    paths: AppPaths,
    runtime: Handle,
    events: mpsc::UnboundedSender<UiEvent>,
    state: SnapshotState,
    ocr: ocr::OcrRuntime,
    inpaint: inpaint::InpaintRuntime,
}

// Win32 window procedures cannot own an application handle.
static ACTIVE: OnceLock<Snapshot> = OnceLock::new();
static HUD_HWND: AtomicIsize = AtomicIsize::new(0);
static PANEL_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn init(
    paths: AppPaths,
    runtime: Handle,
) -> Result<(Snapshot, mpsc::UnboundedReceiver<UiEvent>), String> {
    let (events, receiver) = mpsc::unbounded_channel();
    let snapshot = Snapshot {
        inner: Arc::new(Inner {
            paths,
            runtime,
            events,
            state: SnapshotState::default(),
            ocr: ocr::OcrRuntime::default(),
            inpaint: inpaint::InpaintRuntime::default(),
        }),
    };
    ACTIVE
        .set(snapshot.clone())
        .map_err(|_| "スナップショットは初期化済みです。")?;
    Ok((snapshot, receiver))
}

pub fn register_hud_hwnd(raw: isize) {
    HUD_HWND.store(raw, Ordering::Release);
}

pub fn register_panel_hwnd(raw: isize) {
    PANEL_HWND.store(raw, Ordering::Release);
}

fn hud_hwnd() -> isize {
    HUD_HWND.load(Ordering::Acquire)
}

impl Snapshot {
    pub fn has_translation_model(&self) -> bool {
        self.inner.state.lock().target.is_some()
    }

    fn send(&self, event: UiEvent) -> Result<(), String> {
        self.inner
            .events
            .send(event)
            .map_err(|_| "スナップショット画面は終了しています。".into())
    }

    fn run_on_main_thread(&self, f: impl FnOnce() + Send + 'static) -> Result<(), String> {
        self.send(UiEvent::MainThread(Box::new(f)))
    }
}

/// Call on the window thread before releasing the native windows.
pub fn shutdown() {
    hotkey::shutdown();
    track::detach();
    select::cancel();
    overlay::close();
    if let Some(app) = ACTIVE.get() {
        app.inner.state.lock().clear_session();
        app.inner.ocr.unload();
        app.inner.inpaint.unload();
        let _ = app.send(UiEvent::Close);
    }
    register_hud_hwnd(0);
    register_panel_hwnd(0);
}

async fn on_main_thread<F, T>(app: &Snapshot, f: F) -> Result<T, String>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|e| e.to_string())?;
    rx.await.map_err(|e| e.to_string())
}

async fn close_session_async(app: &Snapshot) {
    app.inner.state.lock().clear_session();
    hotkey::set_esc_active(false);
    let app_for_main = app.clone();
    let _ = on_main_thread(app, move || {
        track::detach();
        select::cancel();
        overlay::close();
        let _ = app_for_main.send(UiEvent::Close);
    })
    .await;
}

async fn start_selection_flow(app: Snapshot, is_reselect: bool) -> Result<(), String> {
    if !is_reselect {
        let enabled = app.inner.state.lock().enabled;
        if !enabled {
            return Err("スナップショットが無効になっています。".into());
        }
    }
    if !models::is_base_installed_in(&app.inner.paths.ocr_dir()) {
        return Err("文字認識（OCR）の基本モデルがダウンロードされていません。".into());
    }
    if !app.has_translation_model() {
        return Err("翻訳モデルが設定されていません。".into());
    }

    {
        let mut guard = app.inner.state.lock();
        guard.selecting = true;
        guard.hud_expanded = false;
    }
    hotkey::set_esc_active(true);

    let app_for_main = app.clone();
    let start_result = on_main_thread(&app, move || -> Result<(), String> {
        overlay::set_minimized(true);
        select::start()?;
        let state = app_for_main.inner.state.lock().hud_state();
        if let Err(err) = app_for_main.send(UiEvent::ShowSelection {
            state,
            preserve_position: is_reselect,
        }) {
            select::cancel();
            return Err(err);
        }
        Ok(())
    })
    .await?;

    if let Err(err) = start_result {
        let hud_state = {
            let mut guard = app.inner.state.lock();
            guard.selecting = false;
            guard.hud_state()
        };
        hotkey::set_esc_active(hud_state.has_region);
        let app_for_cleanup = app.clone();
        let _ = on_main_thread(&app, move || {
            if hud_state.has_region {
                overlay::set_minimized(false);
                let _ = app_for_cleanup.send(UiEvent::Updated(hud_state));
                let _ = app_for_cleanup.send(UiEvent::Visible(true));
            } else {
                let _ = app_for_cleanup.send(UiEvent::Close);
            }
        })
        .await;
        return Err(err);
    }
    // Load the OCR engines while the user chooses a region, keeping the existing idle eviction.
    if !app.inner.ocr.is_loaded() {
        let service = app.clone();
        app.inner.runtime.spawn_blocking(move || {
            service.inner.ocr.warm_in(&service.inner.paths.ocr_dir());
        });
    }
    Ok(())
}

async fn toggle_peek_flow(app: Snapshot) -> Result<bool, String> {
    let update = {
        let mut guard = app.inner.state.lock();
        if guard.region.is_none() || !guard.has_translation() {
            return Ok(false);
        }
        guard.peeking = !guard.peeking;
        (guard.peeking, guard.hud_state())
    };
    let (peeking, hud_state) = update;
    on_main_thread(&app, move || overlay::set_peeking(peeking)).await?;
    let _ = app.send(UiEvent::Updated(hud_state));
    Ok(peeking)
}

// --- Internal callbacks invoked on main / hotkey threads ---

#[cfg(windows)]
pub(crate) fn on_select_finished(region: Region, anchor: Option<WindowAnchor>) {
    let Some(app) = ACTIVE.get().cloned() else {
        select::cancel();
        return;
    };
    overlay::clear_patches();
    overlay::show_frame(region);
    overlay::set_minimized(false);
    select::cancel();
    track::attach(anchor, region);

    let (session_id, hud_state) = {
        let mut guard = app.inner.state.lock();
        guard.session_id = guard.session_id.wrapping_add(1);
        guard.cancel_translation();
        guard.selecting = false;
        guard.region = Some(region);
        guard.recognized = None;
        guard.anchor = anchor;
        guard.translations.clear();
        guard.peeking = false;
        guard.error = None;
        (guard.session_id, guard.hud_state())
    };

    if app
        .send(UiEvent::ShowRegion {
            region,
            state: hud_state,
        })
        .is_ok()
    {
        app.inner
            .runtime
            .clone()
            .spawn(run_translate_task(app, session_id, false));
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn on_select_drag_started() {
    let Some(app) = ACTIVE.get() else {
        return;
    };
    // The selector owns mouse capture during the drag. Keep the toolbar in view and
    // close any popup that could cover the selection area.
    if std::mem::take(&mut app.inner.state.lock().hud_expanded) {
        let _ = app.send(UiEvent::Collapse);
    }
}

pub(crate) fn on_select_cancelled() {
    let Some(app) = ACTIVE.get().cloned() else {
        return;
    };
    let (has_region, session_id, hud_state) = {
        let mut guard = app.inner.state.lock();
        guard.selecting = false;
        guard.hud_expanded = false;
        (guard.region.is_some(), guard.session_id, guard.hud_state())
    };
    hotkey::set_esc_active(has_region);
    if has_region {
        overlay::set_minimized(false);
        let _ = app.send(UiEvent::Visible(true));
        let _ = app.send(UiEvent::Updated(hud_state));
    } else {
        let _ = app.send(UiEvent::Visible(false));
        let app_for_hud = app.clone();
        app.inner.runtime.clone().spawn(async move {
            let app_clone = app_for_hud.clone();
            let _ = on_main_thread(&app_for_hud, move || {
                let should_destroy = {
                    let guard = app_clone.inner.state.lock();
                    !guard.selecting && guard.region.is_none() && guard.session_id == session_id
                };
                if should_destroy {
                    let _ = app_clone.send(UiEvent::Close);
                }
            })
            .await;
        });
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn on_tracked_window_closed() {
    track::detach();
    select::cancel();
    overlay::close();
    hotkey::set_esc_active(false);
    let Some(app) = ACTIVE.get().cloned() else {
        return;
    };
    app.inner.state.lock().clear_session();
    app.inner.runtime.clone().spawn(async move {
        let app_for_hud = app.clone();
        let _ = on_main_thread(&app, move || {
            let _ = app_for_hud.send(UiEvent::Close);
        })
        .await;
    });
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn on_tracked_region_moved(new_region: Region) {
    let Some(app) = ACTIVE.get() else {
        return;
    };
    let mut guard = app.inner.state.lock();
    guard.region = Some(new_region);
    if let Some((region, _)) = guard.recognized.as_mut() {
        *region = new_region;
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn on_tracked_region_resized(new_region: Region) {
    let Some(app) = ACTIVE.get().cloned() else {
        return;
    };
    let (session_id, hud_state) = {
        let mut guard = app.inner.state.lock();
        guard.session_id = guard.session_id.wrapping_add(1);
        guard.cancel_translation();
        guard.region = Some(new_region);
        guard.recognized = None;
        guard.translations.clear();
        guard.peeking = false;
        guard.error = None;
        (guard.session_id, guard.hud_state())
    };
    let _ = app.send(UiEvent::Updated(hud_state));
    app.inner.runtime.clone().spawn(async move {
        // Briefly coalesce rapid drag-resize events before capturing and translating again.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        run_translate_task(app, session_id, false).await;
    });
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn on_hotkey_capture() {
    let Some(app) = ACTIVE.get().cloned() else {
        return;
    };
    app.inner.runtime.clone().spawn(async move {
        let selecting = on_main_thread(&app, select::is_active)
            .await
            .unwrap_or(false);
        if selecting {
            let _ = on_main_thread(&app, || {
                select::cancel();
                on_select_cancelled();
            })
            .await;
            return;
        }
        let missing_ocr = !models::is_base_installed_in(&app.inner.paths.ocr_dir());
        let missing_model = !app.has_translation_model();
        if missing_ocr || missing_model {
            let _ = app.send(UiEvent::SetupRequired {
                missing_ocr,
                missing_model,
            });
            return;
        }
        if let Err(message) = start_selection_flow(app.clone(), false).await {
            let hud = {
                let mut state = app.inner.state.lock();
                state.error = Some(SnapshotHudError::Message(message));
                state.hud_state()
            };
            let _ = app.send(UiEvent::ShowSelection {
                state: hud,
                preserve_position: false,
            });
        }
    });
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn on_hotkey_peek() {
    let Some(app) = ACTIVE.get().cloned() else {
        return;
    };
    app.inner.runtime.clone().spawn(async move {
        let _ = toggle_peek_flow(app).await;
    });
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn on_hotkey_esc() {
    let Some(app) = ACTIVE.get().cloned() else {
        return;
    };
    app.inner.runtime.clone().spawn(async move {
        let selecting = on_main_thread(&app, select::is_active)
            .await
            .unwrap_or(false);
        let expanded = {
            let mut guard = app.inner.state.lock();
            std::mem::take(&mut guard.hud_expanded)
        };
        if expanded {
            let _ = app.send(UiEvent::Collapse);
            return;
        }
        if selecting {
            let _ = on_main_thread(&app, || {
                select::cancel();
                on_select_cancelled();
            })
            .await;
        } else {
            close_session_async(&app).await;
        }
    });
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn on_display_change() {
    let Some(app) = ACTIVE.get().cloned() else {
        return;
    };
    app.inner.runtime.clone().spawn(async move {
        close_session_async(&app).await;
    });
}

// --- Native application actions ---

pub async fn snapshot_sync_config(app: Snapshot, config: SnapshotSyncConfig) -> Result<(), String> {
    let (should_close, refresh, hud_state) = {
        let mut guard = app.inner.state.lock();
        let target_changed = guard.sync_targets(
            config.target,
            config.active_model_ref,
            config.targets_by_ref,
        );
        let translation_changed = target_changed
            || guard.source_lang != config.source_lang
            || guard.source_lang_code != config.source_lang_code
            || guard.target_lang != config.target_lang
            || guard.target_lang_code != config.target_lang_code
            || guard.style_instruction != config.style_instruction
            || guard.glossary != config.glossary;
        guard.enabled = config.enabled;
        guard.inpaint_enabled = config.inpaint_enabled;
        if !guard.inpaint_enabled {
            app.inner.inpaint.unload();
        }
        guard.available_models = config.available_models;
        guard.source_lang = config.source_lang;
        guard.source_lang_code = config.source_lang_code;
        guard.target_lang = config.target_lang;
        guard.target_lang_code = config.target_lang_code;
        guard.style_instruction = config.style_instruction;
        guard.glossary = config.glossary;
        guard.capture_hotkey = config.capture_hotkey;
        guard.peek_hotkey = config.peek_hotkey;
        guard.source_lang_name = config.source_lang_name;
        guard.target_lang_name = config.target_lang_name;
        let should_close = !guard.enabled && (guard.region.is_some() || guard.selecting);
        let refresh =
            if translation_changed && guard.enabled && guard.region.is_some() && !guard.selecting {
                guard.cancel_translation();
                guard.session_id = guard.session_id.wrapping_add(1);
                guard.error = None;
                Some(guard.session_id)
            } else {
                None
            };
        (should_close, refresh, guard.hud_state())
    };

    hotkey::sync(
        config.enabled,
        &hud_state.capture_hotkey,
        &hud_state.peek_hotkey,
    );

    if should_close {
        close_session_async(&app).await;
        return Ok(());
    }

    let _ = app.send(UiEvent::Updated(hud_state));
    if let Some(session_id) = refresh {
        app.inner
            .runtime
            .clone()
            .spawn(run_translate_task(app, session_id, true));
    }
    Ok(())
}

pub async fn snapshot_start(app: Snapshot) -> Result<(), String> {
    start_selection_flow(app, false).await
}

pub async fn snapshot_close(app: Snapshot) -> Result<(), String> {
    close_session_async(&app).await;
    Ok(())
}

pub async fn snapshot_trigger_translate(app: Snapshot) -> Result<(), String> {
    let session_id = {
        let guard = app.inner.state.lock();
        if guard.region.is_none() {
            return Err("選択範囲がありません。".into());
        }
        guard.session_id
    };
    let app_clone = app.clone();
    app.inner.runtime.clone().spawn(async move {
        run_translate_task(app_clone, session_id, false).await;
    });
    Ok(())
}

pub async fn snapshot_reselect(app: Snapshot) -> Result<(), String> {
    start_selection_flow(app, true).await
}

pub async fn snapshot_toggle_peek(app: Snapshot) -> Result<bool, String> {
    toggle_peek_flow(app).await
}

pub fn snapshot_copy_text(app: &Snapshot) -> String {
    overlay::selected_text().unwrap_or_else(|| app.inner.state.lock().translated_text())
}

#[cfg(windows)]
pub fn snapshot_translation_needs_reader() -> bool {
    overlay::has_unplaced_text()
}

#[cfg(windows)]
pub fn snapshot_has_inline_translation() -> bool {
    overlay::has_placed_text()
}

#[cfg(windows)]
fn copy_overlay_selection(text: String) {
    if let Some(app) = ACTIVE.get() {
        let _ = app.send(UiEvent::CopySelectedText(text));
    }
}

pub async fn snapshot_set_model(app: Snapshot, model_ref: String) -> Result<(), String> {
    let (retranslate_session, hud_state) = {
        let mut guard = app.inner.state.lock();
        if !guard.select_target(&model_ref)? {
            return Ok(());
        }
        guard.cancel_translation();
        let retranslate_session =
            if !guard.selecting && guard.region.is_some() && guard.target.is_some() {
                guard.session_id = guard.session_id.wrapping_add(1);
                guard.error = None;
                Some(guard.session_id)
            } else {
                None
            };
        (retranslate_session, guard.hud_state())
    };

    let _ = app.send(UiEvent::ModelSelected(model_ref));
    let _ = app.send(UiEvent::Updated(hud_state));

    if let Some(session_id) = retranslate_session {
        let app_clone = app.clone();
        app.inner.runtime.clone().spawn(async move {
            run_translate_task(app_clone, session_id, true).await;
        });
    }
    Ok(())
}

pub fn snapshot_hud_state(app: &Snapshot) -> SnapshotHudState {
    app.inner.state.lock().hud_state()
}

pub fn set_hud_expanded(app: &Snapshot, expanded: bool) {
    app.inner.state.lock().hud_expanded = expanded;
}
