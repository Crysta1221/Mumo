//! Snapshot screen-translation subsystem: Win32 selection, GDI capture, local OCR, and overlay HUD.

use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicIsize, Ordering},
};

use crate::paths::AppPaths;
use tokio::{
    runtime::Handle,
    sync::{mpsc, watch},
};

use crate::harness::capture::{self, CaptureBlockInput, CaptureBlockRole};

use patch::Patch;
#[cfg(windows)]
use state::WindowAnchor;
use state::{
    Region, SnapshotHudError, SnapshotHudState, SnapshotState, SnapshotSyncConfig,
    TranslationCacheKey,
};

pub(crate) mod hotkey;
#[cfg(windows)]
pub use hotkey::HotkeyRecording;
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
pub(crate) mod uia;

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

fn infer_block_budget(patch: &Patch) -> (Option<CaptureBlockRole>, Option<usize>) {
    let source_chars = patch.source.trim().chars().count();
    if patch.one_line && source_chars <= 32 {
        let width_budget = patch.max_w.max(patch.w) as f32;
        let em = patch.em.max(10.0);
        // Estimate character capacity (conservative for CJK + proportional Latin).
        let max_chars = ((width_budget / (em * 0.72)).round() as usize)
            .max(source_chars.min(4))
            .clamp(4, 48);
        return (Some(CaptureBlockRole::Label), Some(max_chars));
    }
    if patch.weight >= 600 || patch.em >= 22.0 {
        return (Some(CaptureBlockRole::Heading), None);
    }
    (Some(CaptureBlockRole::Body), None)
}

#[cfg(windows)]
fn spawn_stage2_inpaint(
    app: Snapshot,
    session_id: u64,
    region: Region,
    frame: screen::CapturedFrame,
    built_patches: Arc<[Patch]>,
    cancel_rx: watch::Receiver<bool>,
) {
    app.inner.runtime.clone().spawn_blocking(move || {
        let ocr_dir = app.inner.paths.ocr_dir();
        let mut upgraded: Vec<(usize, Arc<patch::Backdrop>)> = Vec::new();
        for (idx, p) in built_patches.iter().enumerate() {
            if *cancel_rx.borrow() {
                return;
            }
            if p.backdrop.is_none() {
                continue;
            }
            if let Some(backdrop) = app.inner.inpaint.repair_patch(
                &ocr_dir,
                &frame.bgra,
                frame.w as i32,
                frame.h as i32,
                p,
                &cancel_rx,
            ) {
                upgraded.push((idx, backdrop));
            }
        }
        // Drop the captured frame buffer immediately once inference completes.
        drop(frame);
        if upgraded.is_empty() || *cancel_rx.borrow() {
            return;
        }
        let refresh = {
            let mut guard = app.inner.state.lock();
            if guard.session_id != session_id || *cancel_rx.borrow() {
                return;
            }
            // Update recognized cache so future re-translations reuse the upgraded backdrops.
            if let Some((rec_region, rec_patches)) = &guard.recognized
                && *rec_region == region
            {
                let mut next = rec_patches.to_vec();
                for &(idx, ref backdrop) in &upgraded {
                    if let Some(slot) = next.get_mut(idx) {
                        slot.backdrop = Some(backdrop.clone());
                    }
                }
                guard.recognized = Some((*rec_region, next.into()));
            }
            // Update currently displayed patches matching by source bounds / coordinates.
            let mut changed = false;
            for p in &mut guard.patches {
                for &(idx, ref backdrop) in &upgraded {
                    if let Some(orig) = built_patches.get(idx)
                        && p.source == orig.source
                        && p.x == orig.x
                        && p.y == orig.y
                    {
                        p.backdrop = Some(backdrop.clone());
                        changed = true;
                        break;
                    }
                }
            }
            changed.then(|| (guard.patches.clone(), guard.peeking))
        };
        if let Some((patches, peeking)) = refresh {
            let service = app.clone();
            let cancel = cancel_rx.clone();
            let _ = app.run_on_main_thread(move || {
                if let Some(cur_region) = current_region(&service, session_id, &cancel) {
                    overlay::show_patches(cur_region, patches, peeking);
                }
            });
        }
    });
}

fn build_translated_patches(built: &[Patch], translations: &[Option<String>]) -> Vec<Patch> {
    built
        .iter()
        .zip(translations)
        .filter_map(|(patch, translated)| {
            let text = translated.as_deref()?.trim();
            if text.is_empty() {
                return None;
            }
            let mut cloned = patch.clone();
            cloned.text = text.to_owned();
            Some(cloned)
        })
        .collect()
}

fn current_region(
    app: &Snapshot,
    session_id: u64,
    cancel: &watch::Receiver<bool>,
) -> Option<Region> {
    let guard = app.inner.state.lock();
    guard
        .region
        .filter(|_| guard.session_id == session_id && !*cancel.borrow())
}

async fn toggle_peek_flow(app: Snapshot) -> Result<bool, String> {
    let update = {
        let mut guard = app.inner.state.lock();
        if guard.region.is_none() || guard.patches.is_empty() {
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

async fn run_translate_task(app: Snapshot, session_id: u64, reuse_capture: bool) {
    let timings = cfg!(debug_assertions)
        .then(|| std::env::var_os("MUMO_SNAPSHOT_TIMINGS"))
        .flatten()
        .filter(|value| value == "1")
        .map(|_| std::time::Instant::now());
    let setup = {
        let mut guard = app.inner.state.lock();
        if guard.session_id != session_id || guard.selecting {
            return;
        }
        let Some(region) = guard.region else {
            return;
        };
        guard.cancel_translation();
        let (cancel_tx, cancel_rx) = watch::channel(false);
        guard.cancel_tx = Some(cancel_tx);
        guard.translating = true;
        guard.error = None;
        let hud_state = guard.hud_state();
        (
            region,
            guard
                .recognized
                .as_ref()
                .filter(|(captured_region, _)| reuse_capture && *captured_region == region)
                .map(|(_, patches)| patches.clone()),
            guard.target.clone(),
            guard.source_lang.clone(),
            guard.source_lang_code.clone(),
            guard.target_lang.clone(),
            guard.target_lang_code.clone(),
            guard.style_instruction.clone(),
            guard.glossary.clone(),
            cancel_rx,
            hud_state,
        )
    };

    let (
        region,
        recognized,
        target,
        source_lang,
        source_lang_code,
        target_lang,
        target_lang_code,
        style_instruction,
        glossary,
        cancel_rx,
        hud_state,
    ) = setup;
    let _ = app.send(UiEvent::Updated(hud_state));

    let Some(target) = target else {
        finish_with_error(
            &app,
            session_id,
            &cancel_rx,
            "翻訳モデルが設定されていません。".to_string(),
        );
        return;
    };

    // Poll model startup alongside OCR on a new local capture. The unfinished future
    // is dropped on cancellation or if the OCR result needs no model requests.
    let prepare_local =
        recognized.is_none() && target.kind == crate::byok::types::ProviderKind::ManagedLocal;
    let mut preparing = std::pin::pin!(async {
        let mut cancel = cancel_rx.clone();
        tokio::select! {
            biased;
            _ = cancel.changed() => Err("翻訳をキャンセルしました。".into()),
            result = crate::byok::prepare_target(&app.inner.paths, &target) => result,
        }
    });
    let mut prepared = None;
    let mut stage2_frame: Option<screen::CapturedFrame> = None;
    let built_patches = if let Some(recognized) = recognized {
        recognized
    } else {
        let app_for_ocr = app.clone();
        let ocr_cancel = cancel_rx.clone();
        let exclude = [
            overlay::hwnd(),
            overlay::frame_hwnd(),
            hud_hwnd(),
            PANEL_HWND.load(Ordering::Acquire),
        ];
        let mut ocr_job = tokio::task::spawn_blocking(
            move || -> Result<(Vec<Patch>, Option<screen::CapturedFrame>), String> {
                let frame = screen::capture_region(region, &exclude)?;
                let ocr_dir = app_for_ocr.inner.paths.ocr_dir();
                let runtime = &app_for_ocr.inner.ocr;
                let lines =
                    runtime.read_in(&ocr_dir, &frame.bgra, frame.w, frame.h, &ocr_cancel)?;
                let blocks: Vec<ocr::Block> = ocr::paragraphs(&lines)
                    .into_iter()
                    .filter(|b| b.text.chars().any(char::is_alphabetic))
                    .collect();
                let mut built: Vec<Patch> = blocks
                    .iter()
                    .map(|block| Patch::new(&frame.bgra, frame.w, frame.h, block, String::new()))
                    .collect();
                uia::refine_patches_with_uia(region, &mut built);
                patch::limit_growth_to_neighbors(&mut built);
                let has_picture = blocks.iter().any(|block| block.glyphs.picture);
                if has_picture {
                    use rayon::prelude::*;
                    blocks
                        .par_iter()
                        .zip(built.par_iter_mut())
                        .for_each(|(block, patch)| {
                            if block.glyphs.picture {
                                patch.keep_picture(&frame.bgra, frame.w, frame.h);
                            }
                        });
                }
                let inpaint_enabled = app_for_ocr.inner.state.lock().inpaint_enabled;
                let keep_frame = has_picture
                    && inpaint_enabled
                    && inpaint::InpaintRuntime::is_available(&ocr_dir);
                Ok((built, keep_frame.then_some(frame)))
            },
        );
        let ocr_result = tokio::select! {
            ocr_result = &mut ocr_job => ocr_result,
            result = &mut preparing, if prepare_local => {
                prepared = Some(result);
                ocr_job.await
            }
        };

        if *cancel_rx.borrow() {
            return;
        }

        match ocr_result {
            Ok(Ok((patches, frame))) => {
                stage2_frame = frame;
                let patches: Arc<[Patch]> = patches.into();
                let mut guard = app.inner.state.lock();
                if guard.session_id != session_id || *cancel_rx.borrow() {
                    return;
                }
                guard.recognized = guard.region.map(|region| (region, patches.clone()));
                patches
            }
            Ok(Err(err)) => {
                finish_with_error(&app, session_id, &cancel_rx, err);
                return;
            }
            Err(err) => {
                finish_with_error(&app, session_id, &cancel_rx, err.to_string());
                return;
            }
        }
    };

    #[cfg(windows)]
    if let Some(frame) = stage2_frame.take() {
        spawn_stage2_inpaint(
            app.clone(),
            session_id,
            region,
            frame,
            built_patches.clone(),
            cancel_rx.clone(),
        );
    } else {
        app.inner.inpaint.unload_if_idle();
    }
    #[cfg(not(windows))]
    let _ = stage2_frame;

    if let Some(started) = timings {
        eprintln!(
            "[snapshot] capture and OCR: {} ms ({} blocks)",
            started.elapsed().as_millis(),
            built_patches.len()
        );
    }

    if built_patches.is_empty() {
        let hud_state = {
            let mut guard = app.inner.state.lock();
            if guard.session_id != session_id || *cancel_rx.borrow() {
                return;
            }
            guard.translating = false;
            guard.cancel_tx = None;
            guard.patches.clear();
            guard.peeking = false;
            guard.error = Some(SnapshotHudError::Message(
                "文字が検出されませんでした。".into(),
            ));
            guard.hud_state()
        };
        let _ = on_main_thread(&app, overlay::clear_patches).await;
        let _ = app.send(UiEvent::Updated(hud_state));
        return;
    }

    let keys: Vec<TranslationCacheKey> = built_patches
        .iter()
        .map(|p| {
            TranslationCacheKey::new(
                &target,
                source_lang.as_deref(),
                &target_lang,
                style_instruction.as_deref(),
                &glossary,
                &p.source,
            )
        })
        .collect();

    let mut translations: Vec<Option<String>> = {
        let guard = app.inner.state.lock();
        keys.iter()
            .map(|key| guard.cache.get(key).map(str::to_string))
            .collect()
    };

    let mut first_occurrence: std::collections::HashMap<&str, usize> =
        std::collections::HashMap::new();
    let mut duplicates = vec![Vec::new(); built_patches.len()];
    let mut uncached = Vec::new();
    for (index, patch) in built_patches.iter().enumerate() {
        if translations[index].is_some() {
            continue;
        }
        if let Some(&first) = first_occurrence.get(patch.source.as_str()) {
            duplicates[first].push(index);
        } else {
            first_occurrence.insert(patch.source.as_str(), index);
            let (role, max_chars) = infer_block_budget(patch);
            uncached.push(CaptureBlockInput {
                id: index,
                text: patch.source.clone(),
                role,
                max_chars,
            });
        }
    }

    if !uncached.is_empty() {
        let initial_patches = build_translated_patches(&built_patches, &translations);
        if !initial_patches.is_empty() {
            let initial_update = {
                let mut guard = app.inner.state.lock();
                if guard.session_id == session_id && !*cancel_rx.borrow() {
                    guard.patches = initial_patches.clone();
                    Some((guard.peeking, guard.hud_state()))
                } else {
                    None
                }
            };
            if let Some((peeking, hud_state)) = initial_update {
                let service = app.clone();
                let cancel = cancel_rx.clone();
                let _ = on_main_thread(&app, move || {
                    if let Some(region) = current_region(&service, session_id, &cancel) {
                        overlay::show_patches(region, initial_patches, peeking);
                    }
                })
                .await;
                let _ = app.send(UiEvent::Updated(hud_state));
            }
        }

        let target_lang_code_opt =
            (!target_lang_code.trim().is_empty()).then_some(target_lang_code.as_str());
        let prepared = if prepare_local {
            let result = match prepared {
                Some(result) => result,
                None => preparing.await,
            };
            match result {
                Ok(prepared) => Some(prepared),
                Err(error) => {
                    finish_with_error(&app, session_id, &cancel_rx, error);
                    return;
                }
            }
        } else {
            None
        };
        let mut first_output = true;
        let translate_res = capture::translate_blocks(
            &app.inner.paths,
            &target,
            prepared,
            &uncached,
            source_lang.as_deref(),
            source_lang_code.as_deref(),
            &target_lang,
            target_lang_code_opt,
            style_instruction.as_deref(),
            &glossary,
            cancel_rx.clone(),
            |batch| {
                if let Some(started) = timings.filter(|_| first_output) {
                    eprintln!(
                        "[snapshot] first translation: {} ms",
                        started.elapsed().as_millis()
                    );
                    first_output = false;
                }
                for item in batch {
                    if let Some(slot) = translations.get_mut(item.id) {
                        *slot = Some(item.text.clone());
                        for &index in &duplicates[item.id] {
                            translations[index] = Some(item.text.clone());
                        }
                    }
                }
                let ready_patches = build_translated_patches(&built_patches, &translations);
                let update = {
                    let mut guard = app.inner.state.lock();
                    for item in batch {
                        if let Some(key) = keys.get(item.id)
                            && !item.text.trim().is_empty()
                        {
                            guard.cache.insert(key.clone(), item.text.clone());
                        }
                    }
                    if guard.session_id != session_id || *cancel_rx.borrow() {
                        None
                    } else {
                        guard.patches = ready_patches.clone();
                        let peeking = guard.peeking;
                        let hud_state = (!ready_patches.is_empty()).then(|| guard.hud_state());
                        Some((peeking, hud_state))
                    }
                };
                if let Some((peeking, hud_state)) = update {
                    if !ready_patches.is_empty() {
                        let service = app.clone();
                        let cancel = cancel_rx.clone();
                        let _ = app.run_on_main_thread(move || {
                            if let Some(region) = current_region(&service, session_id, &cancel) {
                                overlay::show_patches(region, ready_patches, peeking);
                            }
                        });
                    }
                    if let Some(hud_state) = hud_state {
                        let _ = app.send(UiEvent::Updated(hud_state));
                    }
                }
            },
        )
        .await;

        if let Err(err) = translate_res {
            if !*cancel_rx.borrow() {
                finish_with_error(&app, session_id, &cancel_rx, err);
            }
            return;
        }

        if *cancel_rx.borrow() {
            return;
        }
    }

    if let Some(started) = timings {
        eprintln!(
            "[snapshot] translation ready: {} ms",
            started.elapsed().as_millis()
        );
    }
    let final_patches = build_translated_patches(&built_patches, &translations);
    let missing_blocks = built_patches.len() - final_patches.len();

    let (peeking, hud_state) = {
        let mut guard = app.inner.state.lock();
        if guard.session_id != session_id || *cancel_rx.borrow() {
            return;
        }
        guard.translating = false;
        guard.cancel_tx = None;
        guard.patches = final_patches.clone();
        guard.error = (missing_blocks > 0)
            .then_some(SnapshotHudError::IncompleteTranslation { missing_blocks });
        (guard.peeking, guard.hud_state())
    };

    let service = app.clone();
    let cancel = cancel_rx.clone();
    let _ = on_main_thread(&app, move || {
        if let Some(region) = current_region(&service, session_id, &cancel) {
            overlay::show_patches(region, final_patches, peeking);
            let _ = service.send(UiEvent::Updated(hud_state));
        }
    })
    .await;
}

fn finish_with_error(
    app: &Snapshot,
    session_id: u64,
    cancel_rx: &watch::Receiver<bool>,
    err: String,
) {
    let hud_state = {
        let mut guard = app.inner.state.lock();
        if guard.session_id != session_id || *cancel_rx.borrow() {
            return;
        }
        guard.translating = false;
        guard.cancel_tx = None;
        guard.error = Some(SnapshotHudError::Message(err));
        guard.hud_state()
    };
    let _ = app.send(UiEvent::Updated(hud_state));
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
        guard.patches.clear();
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
        guard.patches.clear();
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
        let target_changed = guard.target != config.target;
        let translation_changed = target_changed
            || guard.source_lang != config.source_lang
            || guard.source_lang_code != config.source_lang_code
            || guard.target_lang != config.target_lang
            || guard.target_lang_code != config.target_lang_code
            || guard.style_instruction != config.style_instruction
            || guard.glossary != config.glossary;
        // Reconfiguring an existing connection can point its unchanged model ID at another server.
        if target_changed && guard.active_model_ref == config.active_model_ref {
            guard.cache = Default::default();
        }
        guard.enabled = config.enabled;
        guard.inpaint_enabled = config.inpaint_enabled;
        if !guard.inpaint_enabled {
            app.inner.inpaint.unload();
        }
        guard.targets_by_ref = config.targets_by_ref;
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
        guard.active_model_ref = config.active_model_ref;
        guard.target = config.target;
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
        if guard.active_model_ref.as_deref() == Some(model_ref.as_str()) {
            return Ok(());
        }
        let target = guard
            .targets_by_ref
            .get(&model_ref)
            .cloned()
            .ok_or("選択したモデルが見つかりません。")?;
        guard.target = Some(target);
        guard.active_model_ref = Some(model_ref.clone());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_unchanged_provider_results_in_the_full_translation() {
        let mut source = Patch::status("", 80);
        source.source = "Mumo".into();
        let built = [source.clone(), source.clone(), source];
        let translations = [Some("Mumo".into()), Some(" ".into()), None];
        let result = build_translated_patches(&built, &translations);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "Mumo");
    }
}
