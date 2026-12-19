use super::*;

fn patch(text: &str, width: i32) -> Patch {
    let mut patch = Patch::status("", width);
    patch.source = text.to_owned();
    patch
}

fn with_recognition(patches: Vec<Patch>) -> SnapshotStateInner {
    let mut state = SnapshotStateInner::default();
    let region = Region {
        x: 0,
        y: 0,
        w: 100,
        h: 100,
    };
    state.region = Some(region);
    state.recognized = Some((region, patches.into()));
    state
}

fn plan(state: &SnapshotStateInner, uses_layout_hints: bool) -> TranslationWorkPlan {
    let context = Arc::new(TranslationCacheContext::new(
        1,
        None,
        None,
        "Japanese",
        "ja",
        None,
        &[],
    ));
    let (_, built_patches) = state.recognized.as_ref().unwrap();
    plan_translation_work(&state.cache, built_patches, &context, uses_layout_hints)
}

#[test]
fn keeps_unchanged_provider_results_in_the_full_translation() {
    let source = patch("Mumo", 80);
    let mut state = with_recognition(vec![source.clone(), source.clone(), source]);
    state.translations = vec![Some("Mumo".into()), Some(" ".into()), None];
    let result = state.overlay_patches();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].text, "Mumo");
    assert_eq!(state.translated_text(), "Mumo");
}

#[test]
fn inpaint_and_translation_are_composed_in_either_completion_order() {
    for inpaint_first in [false, true] {
        let source = patch("Table", 60);
        let mut state = with_recognition(vec![source.clone(), source]);
        let mut work = plan(&state, true);
        let backdrop = Arc::new(patch::Backdrop {
            w: 1,
            h: 1,
            bgra: vec![1, 2, 3, 255],
        });
        let upgrade = || vec![(1, backdrop.clone())];
        if inpaint_first {
            assert!(!state.apply_backdrops(upgrade()));
        }

        let (_tx, rx) = watch::channel(false);
        assert!(work.results.apply_batch(
            &mut state,
            0,
            &rx,
            &[CaptureBlockOutput {
                id: 0,
                text: "表".into()
            }],
        ));
        // Completion must not regenerate the display from the old image.
        assert!(work.results.finish(&mut state, 0, &rx));
        if !inpaint_first {
            assert!(state.apply_backdrops(upgrade()));
        }
        let shown = state.overlay_patches();
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[1].text, "表");
        assert!(shown[0].backdrop.is_none());
        assert_eq!(shown[1].backdrop, Some(backdrop));
        assert!(state.error.is_none());
    }
}

#[test]
fn cache_and_deduplication_use_layout_hints_only_when_sent() {
    let mut label = patch("Table", 30);
    label.one_line = true;
    let mut wide_label = label.clone();
    wide_label.w = 150;
    wide_label.max_w = 150;
    let body = patch("Table", 30);
    let mut state = with_recognition(vec![label.clone(), body, wide_label, label]);
    let mut work = plan(&state, true);
    assert_eq!(
        work.uncached
            .iter()
            .map(|block| block.id)
            .collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert_eq!(work.uncached[0].role, Some(CaptureBlockRole::Label));
    assert_eq!(work.uncached[1].role, Some(CaptureBlockRole::Body));
    assert_ne!(work.uncached[0].max_chars, work.uncached[2].max_chars);

    let (_tx, rx) = watch::channel(false);
    assert!(work.results.apply_batch(
        &mut state,
        0,
        &rx,
        &[CaptureBlockOutput {
            id: 0,
            text: "表".into()
        }],
    ));
    assert_eq!(
        state.translations,
        [Some("表".into()), None, None, Some("表".into())]
    );
    let cached = plan(&state, true);
    assert_eq!(
        cached
            .uncached
            .iter()
            .map(|block| block.id)
            .collect::<Vec<_>>(),
        [1, 2]
    );

    let plain = plan(&state, false);
    assert_eq!(plain.uncached.len(), 1);
    assert_eq!(plain.uncached[0].role, None);
    assert_eq!(plain.uncached[0].max_chars, None);
}

#[test]
fn late_or_cancelled_batches_do_not_mutate_cache_or_display() {
    let mut state = with_recognition(vec![patch("Table", 60)]);
    let mut work = plan(&state, true);
    let batch = [CaptureBlockOutput {
        id: 0,
        text: "古い翻訳".into(),
    }];
    let (tx, rx) = watch::channel(false);
    assert!(!work.results.apply_batch(&mut state, 1, &rx, &batch));
    tx.send(true).unwrap();
    assert!(!work.results.apply_batch(&mut state, 0, &rx, &batch));
    assert!(!work.results.finish(&mut state, 0, &rx));
    assert_eq!(state.overlay_patches().len(), 0);
    assert_eq!(plan(&state, true).uncached.len(), 1);
}

#[test]
fn fresh_capture_and_repairs_publish_with_the_first_translation() {
    let mut state = with_recognition(vec![patch("Old", 60)]);
    state.translations = vec![Some("Old result".into())];
    let mut fresh = with_recognition(vec![patch("New", 80)]);
    let mut work = plan(&fresh, false);
    state.pending_capture = fresh.recognized.take();
    let backdrop = Arc::new(patch::Backdrop {
        w: 1,
        h: 1,
        bgra: vec![0; 4],
    });
    assert!(!state.apply_backdrops(vec![(0, backdrop.clone())]));
    let previous = state.overlay_patches();
    assert_eq!(previous[0].source, "Old");
    assert!(previous[0].backdrop.is_none());
    let (tx, rx) = watch::channel(false);
    state.cancel_tx = Some(tx);
    assert!(work.results.apply_batch(
        &mut state,
        0,
        &rx,
        &[CaptureBlockOutput {
            id: 0,
            text: "<b>New</b> result".into(),
        }]
    ));
    assert!(work.results.finish(&mut state, 0, &rx));
    let shown = state.overlay_patches();
    assert_eq!(shown[0].source, "New");
    assert_eq!(shown[0].backdrop, Some(backdrop));
    assert_eq!(state.translated_text(), "New result");
    state.cancel_translation();
    assert!(!state.is_translation_current(0, &rx));
}

#[test]
fn cancellation_discards_unpublished_ocr() {
    let mut state = with_recognition(vec![patch("Old", 60)]);
    state.translations = vec![Some("Previous".into())];
    state.pending_capture = with_recognition(vec![patch("New", 60)]).recognized;
    state.cancel_translation();
    assert!(state.pending_capture.is_none());
    assert_eq!(state.overlay_patches()[0].source, "Old");
    assert_eq!(state.translated_text(), "Previous");
}
