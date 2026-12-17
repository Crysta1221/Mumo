//! Capture-to-translation jobs and ordered overlay updates for Snapshot.

use std::collections::HashMap;
use std::sync::{Arc, atomic::Ordering};

use tokio::sync::watch;

use crate::byok::{is_plamo_ollama_model, types::ProviderKind};
use crate::harness::capture::{self, CaptureBlockInput, CaptureBlockOutput, CaptureBlockRole};

use super::inpaint::InpaintRuntime;
use super::patch::{self, Patch};
use super::state::{
    Region, SnapshotHudError, SnapshotHudState, SnapshotStateInner, TranslationCache,
    TranslationCacheContext, TranslationCacheKey, VersionedTarget,
};
use super::{PANEL_HWND, Snapshot, UiEvent, hud_hwnd, ocr, on_main_thread, overlay, screen, uia};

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
    frame: screen::CapturedFrame,
    built_patches: Arc<[Patch]>,
    cancel_rx: watch::Receiver<bool>,
) {
    app.inner.runtime.clone().spawn_blocking(move || {
        let ocr_dir = app.inner.paths.ocr_dir();
        let mut upgraded: Vec<(usize, Arc<patch::Backdrop>)> = Vec::new();
        for (idx, p) in built_patches.iter().enumerate() {
            {
                let guard = app.inner.state.lock();
                if !guard.inpaint_enabled || !guard.is_translation_current(session_id, &cancel_rx) {
                    return;
                }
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
            if !guard.inpaint_enabled || !guard.is_translation_current(session_id, &cancel_rx) {
                return;
            }
            guard.apply_backdrops(upgraded)
        };
        if refresh {
            let service = app.clone();
            let _ = app.run_on_main_thread(move || {
                render_current_translation(&service, session_id, &cancel_rx, false);
            });
        }
    });
}

/// Run on the window thread: queued callbacks may outlive the state that queued them.
fn render_current_translation(
    app: &Snapshot,
    session_id: u64,
    cancel_rx: &watch::Receiver<bool>,
    update_hud: bool,
) {
    let (region, patches, peeking, hud_state) = {
        let guard = app.inner.state.lock();
        let Some(region) = guard.region else {
            return;
        };
        if !guard.is_translation_current(session_id, cancel_rx) {
            return;
        }
        (
            region,
            guard.overlay_patches(),
            guard.peeking,
            update_hud.then(|| guard.hud_state()),
        )
    };
    if patches.is_empty() {
        overlay::clear_patches();
    } else {
        overlay::show_patches(region, patches, peeking);
    }
    if let Some(hud_state) = hud_state {
        let _ = app.send(UiEvent::Updated(hud_state));
    }
}

async fn render_translation_and_hud(
    app: &Snapshot,
    session_id: u64,
    cancel_rx: &watch::Receiver<bool>,
) {
    let service = app.clone();
    let cancel = cancel_rx.clone();
    let _ = on_main_thread(app, move || {
        render_current_translation(&service, session_id, &cancel, true);
    })
    .await;
}

struct TranslateJobSetup {
    region: Region,
    recognized: Option<Arc<[Patch]>>,
    target: Option<VersionedTarget>,
    source_lang: Option<String>,
    source_lang_code: Option<String>,
    target_lang: String,
    target_lang_code: String,
    style_instruction: Option<String>,
    glossary: Vec<crate::harness::capture::GlossaryEntryInput>,
    cancel_rx: watch::Receiver<bool>,
    hud_state: SnapshotHudState,
}

struct TranslationWorkPlan {
    uncached: Vec<CaptureBlockInput>,
    results: TranslationResults,
}

struct TranslationResults {
    keys: Vec<TranslationCacheKey>,
    // Retain the previous overlay until this job has its first result.
    pending: Option<Vec<Option<String>>>,
    duplicates: Vec<Vec<usize>>,
}

impl TranslationResults {
    fn take_cached(&mut self) -> Option<Vec<Option<String>>> {
        if self
            .pending
            .as_ref()
            .is_some_and(|text| text.iter().any(Option::is_some))
        {
            self.pending.take()
        } else {
            None
        }
    }

    fn apply_batch(
        &mut self,
        state: &mut SnapshotStateInner,
        session_id: u64,
        cancel_rx: &watch::Receiver<bool>,
        batch: &[CaptureBlockOutput],
    ) -> bool {
        if !state.is_translation_current(session_id, cancel_rx) {
            return false;
        }
        let mut changed = false;
        for item in batch {
            let text = item.text.trim();
            let Some(key) = self.keys.get(item.id).filter(|_| !text.is_empty()) else {
                continue;
            };
            if let Some(pending) = self.pending.take() {
                state.publish_translations(pending);
            }
            state.translations[item.id] = Some(text.to_owned());
            for &index in &self.duplicates[item.id] {
                state.translations[index] = Some(text.to_owned());
            }
            state.cache.insert(key.clone(), text.to_owned());
            changed = true;
        }
        changed
    }

    fn finish(
        self,
        state: &mut SnapshotStateInner,
        session_id: u64,
        cancel_rx: &watch::Receiver<bool>,
    ) -> bool {
        if !state.is_translation_current(session_id, cancel_rx) {
            return false;
        }
        if let Some(pending) = self.pending {
            state.publish_translations(pending);
        }
        state.translating = false;
        // Keep the sender until the next job invalidates queued renders and inpaint work.
        let missing_blocks = state.missing_translations();
        state.error = (missing_blocks > 0)
            .then_some(SnapshotHudError::IncompleteTranslation { missing_blocks });
        true
    }
}

fn prepare_translate_job(
    app: &Snapshot,
    session_id: u64,
    reuse_capture: bool,
) -> Option<TranslateJobSetup> {
    let mut guard = app.inner.state.lock();
    if guard.session_id != session_id || guard.selecting {
        return None;
    }
    let region = guard.region?;
    guard.cancel_translation();
    let (cancel_tx, cancel_rx) = watch::channel(false);
    guard.cancel_tx = Some(cancel_tx);
    guard.translating = true;
    guard.error = None;
    let hud_state = guard.hud_state();
    let recognized = guard
        .recognized
        .as_ref()
        .filter(|(captured_region, _)| reuse_capture && *captured_region == region)
        .map(|(_, patches)| patches.clone());
    Some(TranslateJobSetup {
        region,
        recognized,
        target: guard.target.clone(),
        source_lang: guard.source_lang.clone(),
        source_lang_code: guard.source_lang_code.clone(),
        target_lang: guard.target_lang.clone(),
        target_lang_code: guard.target_lang_code.clone(),
        style_instruction: guard.style_instruction.clone(),
        glossary: guard.glossary.clone(),
        cancel_rx,
        hud_state,
    })
}

fn capture_and_ocr_patches(
    app: &Snapshot,
    region: Region,
    exclude: &[isize],
    cancel_rx: &watch::Receiver<bool>,
) -> Result<(Vec<Patch>, Option<screen::CapturedFrame>), String> {
    let frame = screen::capture_region(region, exclude)?;
    let ocr_dir = app.inner.paths.ocr_dir();
    let runtime = &app.inner.ocr;
    let lines = runtime.read_in(&ocr_dir, &frame.bgra, frame.w, frame.h, cancel_rx)?;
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
    let inpaint_enabled = app.inner.state.lock().inpaint_enabled;
    let keep_frame = has_picture && inpaint_enabled && InpaintRuntime::is_available(&ocr_dir);
    Ok((built, keep_frame.then_some(frame)))
}

async fn finish_empty_ocr(app: &Snapshot, session_id: u64, cancel_rx: &watch::Receiver<bool>) {
    {
        let mut guard = app.inner.state.lock();
        if !guard.is_translation_current(session_id, cancel_rx) {
            return;
        }
        guard.translating = false;
        guard.publish_translations(Vec::new());
        guard.peeking = false;
        guard.error = Some(SnapshotHudError::Message(
            "文字が検出されませんでした。".into(),
        ));
    }
    render_translation_and_hud(app, session_id, cancel_rx).await;
}

fn plan_translation_work(
    cache: &TranslationCache,
    built_patches: &[Patch],
    context: &Arc<TranslationCacheContext>,
    uses_layout_hints: bool,
) -> TranslationWorkPlan {
    let (keys, layouts): (Vec<_>, Vec<_>) = built_patches
        .iter()
        .map(|patch| {
            let (role, max_chars) = if uses_layout_hints {
                infer_block_budget(patch)
            } else {
                (None, None)
            };
            (
                context.key(&patch.source, role, max_chars),
                (role, max_chars),
            )
        })
        .unzip();
    let translations: Vec<Option<String>> = keys
        .iter()
        .map(|key| cache.get(key).map(str::to_owned))
        .collect();

    let mut first_occurrence: HashMap<&TranslationCacheKey, usize> = HashMap::new();
    let mut duplicates = vec![Vec::new(); built_patches.len()];
    let mut uncached = Vec::new();
    for (index, patch) in built_patches.iter().enumerate() {
        if translations[index].is_some() {
            continue;
        }
        let key = &keys[index];
        if let Some(&first) = first_occurrence.get(key) {
            duplicates[first].push(index);
        } else {
            first_occurrence.insert(key, index);
            let (role, max_chars) = layouts[index];
            uncached.push(CaptureBlockInput {
                id: index,
                text: patch.source.clone(),
                role,
                max_chars,
            });
        }
    }

    TranslationWorkPlan {
        uncached,
        results: TranslationResults {
            keys,
            pending: Some(translations),
            duplicates,
        },
    }
}

async fn show_cached_initial_patches(
    app: &Snapshot,
    session_id: u64,
    cancel_rx: &watch::Receiver<bool>,
    translations: Vec<Option<String>>,
) {
    {
        let mut guard = app.inner.state.lock();
        if !guard.is_translation_current(session_id, cancel_rx) {
            return;
        }
        guard.publish_translations(translations);
    }
    render_translation_and_hud(app, session_id, cancel_rx).await;
}

async fn finish_translation_success(
    app: &Snapshot,
    session_id: u64,
    cancel_rx: &watch::Receiver<bool>,
    results: TranslationResults,
) {
    if results.finish(&mut app.inner.state.lock(), session_id, cancel_rx) {
        render_translation_and_hud(app, session_id, cancel_rx).await;
    }
}

pub(super) async fn run_translate_task(app: Snapshot, session_id: u64, reuse_capture: bool) {
    let timings = cfg!(debug_assertions)
        .then(|| std::env::var_os("MUMO_SNAPSHOT_TIMINGS"))
        .flatten()
        .filter(|value| value == "1")
        .map(|_| std::time::Instant::now());
    let Some(TranslateJobSetup {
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
    }) = prepare_translate_job(&app, session_id, reuse_capture)
    else {
        return;
    };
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
    let prepare_local = recognized.is_none() && target.target.kind == ProviderKind::ManagedLocal;
    let mut preparing = std::pin::pin!(async {
        let mut cancel = cancel_rx.clone();
        tokio::select! {
            biased;
            _ = cancel.changed() => Err("翻訳をキャンセルしました。".into()),
            result = crate::byok::prepare_target(&app.inner.paths, &target.target) => result,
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
        let mut ocr_job = tokio::task::spawn_blocking(move || {
            capture_and_ocr_patches(&app_for_ocr, region, &exclude, &ocr_cancel)
        });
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
                guard.pending_capture = Some((region, patches.clone()));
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
        finish_empty_ocr(&app, session_id, &cancel_rx).await;
        return;
    }

    let cache_context = Arc::new(TranslationCacheContext::new(
        target.generation,
        source_lang.as_deref(),
        source_lang_code.as_deref(),
        &target_lang,
        &target_lang_code,
        style_instruction.as_deref(),
        &glossary,
    ));
    let uses_layout_hints = !target.target.translation_only
        && !(target.target.kind == ProviderKind::Ollama
            && is_plamo_ollama_model(&target.target.model));
    let TranslationWorkPlan {
        uncached,
        mut results,
    } = {
        let guard = app.inner.state.lock();
        plan_translation_work(
            &guard.cache,
            &built_patches,
            &cache_context,
            uses_layout_hints,
        )
    };

    if !uncached.is_empty() {
        if let Some(cached) = results.take_cached() {
            show_cached_initial_patches(&app, session_id, &cancel_rx, cached).await;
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
            &target.target,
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
                let changed =
                    results.apply_batch(&mut app.inner.state.lock(), session_id, &cancel_rx, batch);
                if changed {
                    let service = app.clone();
                    let cancel = cancel_rx.clone();
                    let _ = app.run_on_main_thread(move || {
                        render_current_translation(&service, session_id, &cancel, true);
                    });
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
    finish_translation_success(&app, session_id, &cancel_rx, results).await;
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
        if guard.pending_capture.is_some() {
            guard.cancel_translation();
        } else {
            guard.translating = false;
        }
        guard.error = Some(SnapshotHudError::Message(err));
        guard.hud_state()
    };
    let _ = app.send(UiEvent::Updated(hud_state));
}

#[cfg(test)]
mod tests;
