use super::super::models::OPTIONAL_PACKS;
use super::*;

#[test]
fn scripts_match_models_catalog_ids() {
    let script_ids: Vec<_> = SCRIPTS.iter().map(|s| s.id).collect();
    let pack_ids: Vec<_> = OPTIONAL_PACKS.iter().map(|p| p.id).collect();
    assert_eq!(script_ids, pack_ids);
}

#[test]
fn ctc_decode_and_wide_gaps_and_arabic_rtl() {
    let chars = ["", "a", "b"];
    #[rustfmt::skip]
        let probs = [
            0.1, 0.8, 0.1,
            0.1, 0.8, 0.1,
            0.9, 0.0, 0.1,
            0.1, 0.8, 0.1,
            0.0, 0.1, 0.9,
        ];
    assert_eq!(ctc_decode(&probs, 3, &chars).text, "aab");
    assert!(ctc_decode(&[0.3, 0.4, 0.3], 3, &["", "a", "b"]).confidence < TEXT_SCORE);

    let word = |start: f32, letters: usize| (start, start + 0.02 * (letters - 1) as f32, letters);
    let menu = [word(0.0, 6), word(0.15, 4), word(0.36, 4), word(0.58, 5)];
    assert_eq!(wide_gaps(&menu).len(), 2);

    assert_eq!(logical_order("2026 ابحرم"), "مرحبا 2026");
    assert_eq!(logical_order("ابت hello world مالس"), "سلام hello world تبا");
}

#[test]
fn script_wrote_filters_foreign_guesses() {
    let cyrillic = SCRIPTS.iter().find(|s| s.id == "cyrillic").unwrap();
    let korean = SCRIPTS.iter().find(|s| s.id == "korean").unwrap();
    assert!(cyrillic.wrote("Язык можно изменить", 0.6));
    assert!(!cyrillic.wrote("Mnopeite va alξEtE tn", 0.95));
    assert!(korean.wrote("Windows 설정", 0.95));
    assert!(!korean.wrote("Windows 설정", 0.6));
}

#[test]
fn sample_chw_uses_area_averaging_to_preserve_thin_strokes_on_downscale() {
    // 9x3 white canvas with a 1px black vertical stroke at x=3, downscaled 3x to 3x1.
    let (w, h) = (9usize, 3usize);
    let mut bgra = vec![255u8; w * h * 4];
    for y in 0..h {
        let idx = (y * w + 3) * 4;
        bgra[idx..idx + 3].copy_from_slice(&[0, 0, 0]);
    }
    let img = BgraPadded::from_bgra_padded(&bgra, w, h, 0);
    let sampled = img.sample_chw((0, 0, w, h), 3, 1, 3);
    // Output column 1 covers source columns [3..6), where 1 of 3 columns is -1.0 and 2 are +1.0.
    let expected = (1.0 + 1.0 - 1.0) / 3.0;
    assert!(
        (sampled[1] - expected).abs() < 1e-4,
        "expected area-averaged stroke {expected}, got {}",
        sampled[1]
    );
    // Untouched columns 0 and 2 remain pure white (+1.0).
    assert!((sampled[0] - 1.0).abs() < 1e-4);
    assert!((sampled[2] - 1.0).abs() < 1e-4);
}

#[test]
fn read_in_aborts_immediately_when_cancelled() {
    let runtime = OcrRuntime::default();
    let empty_dir = tempfile::tempdir().unwrap();
    let (_tx, rx) = tokio::sync::watch::channel(true);
    let err = runtime
        .read_in(empty_dir.path(), &[0u8; 16], 2, 2, &rx)
        .expect_err("cancelled OCR must abort before model check");
    assert_eq!(err, OCR_CANCELLED);
}
