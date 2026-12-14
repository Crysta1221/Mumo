use super::super::models::OPTIONAL_PACKS;
use super::*;

fn at(x: i32, y: i32, w: i32, h: i32, text: &str) -> Line {
    Line {
        glyphs: Glyphs {
            x,
            y,
            w,
            h,
            letters: h,
            bg: [0; 3],
            fg: [255; 3],
            stem: 2,
            family: FontFamily::Sans,
            italic: false,
            icon: false,
            picture: false,
        },
        text: text.into(),
    }
}

fn l(x: i32, y: i32, w: i32, text: &str) -> Line {
    at(x, y, w, 18, text)
}

#[test]
fn scripts_match_models_catalog_ids() {
    let script_ids: Vec<_> = SCRIPTS.iter().map(|s| s.id).collect();
    let pack_ids: Vec<_> = OPTIONAL_PACKS.iter().map(|p| p.id).collect();
    assert_eq!(script_ids, pack_ids);
}

#[test]
fn paragraphs_group_wrapped_prose_columns_and_japanese_without_spaces() {
    let wrapped = [
        l(0, 0, 500, "The quick update changes how"),
        l(0, 24, 300, "tasks are scheduled."),
    ];
    let joined = paragraphs(&wrapped);
    assert_eq!(joined.len(), 1);
    assert_eq!(
        joined[0].text,
        "The quick update changes how tasks are scheduled."
    );

    let columns = [
        l(0, 0, 200, "Create standalone project"),
        l(300, 0, 200, "Project Online PWA data is"),
        l(0, 24, 210, "files, or connect to share"),
        l(300, 24, 190, "saved to the SharePoint"),
        l(0, 48, 120, "your projects."),
        l(300, 48, 140, "content database."),
    ];
    let col_texts: Vec<_> = paragraphs(&columns).into_iter().map(|b| b.text).collect();
    assert_eq!(
        col_texts,
        [
            "Create standalone project files, or connect to share your projects.",
            "Project Online PWA data is saved to the SharePoint content database.",
        ]
    );

    let ja = [
        l(0, 0, 400, "取扱説明書をよく読んで、"),
        l(0, 26, 400, "正しく使ってください。"),
    ];
    assert_eq!(
        paragraphs(&ja)[0].text,
        "取扱説明書をよく読んで、正しく使ってください。"
    );
}

#[test]
fn match_rows_and_columns_unify_label_sizes() {
    let block = |x, (y, h), em, bold, fg| {
        let glyphs = Glyphs {
            x,
            y,
            w: 40,
            h,
            letters: h,
            bg: [40, 120, 40],
            fg,
            stem: 1,
            family: FontFamily::Sans,
            italic: false,
            icon: false,
            picture: false,
        };
        Block {
            glyphs,
            lines: 1,
            line_spacing: None,
            em: em as f32,
            weight: if bold { 700 } else { 400 },
            family: FontFamily::Sans,
            italic: false,
            align: TextAlign::Left,
            text: "x".into(),
        }
    };
    let (white, black, label, heading) = ([255; 3], [0; 3], (0, 14), (-6, 22));
    let mut row = [
        block(0, label, 17, true, white),
        block(50, label, 13, false, white),
        block(100, label, 17, true, white),
        block(150, label, 12, false, black),
        block(200, heading, 19, true, white),
    ];
    match_rows(&mut row);
    let got: Vec<_> = row
        .iter()
        .map(|b| (b.em.round() as i32, b.weight >= 700))
        .collect();
    assert_eq!(
        got,
        [(17, true), (17, true), (17, true), (12, false), (19, true)]
    );
}

#[test]
fn font_size_separates_cjk_latin_and_detects_centered_paragraphs() {
    let jp = font_size(18, "設定を保存");
    let accented = font_size(18, "Résumé");
    let lower = font_size(12, "save");
    assert!((jp - (17.0 / 0.88)).abs() < 0.05);
    assert!((accented - (17.0 / 0.72)).abs() < 0.05);
    assert!((lower - (11.0 / 0.52)).abs() < 0.05);

    let centered = [
        l(90, 0, 120, "Centered first line for paragraph detection"),
        l(110, 22, 80, "second line here"),
    ];
    let blocks = paragraphs(&centered);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].align, TextAlign::Center);
}

#[test]
fn a_trimmed_line_does_not_make_a_paragraph_right_aligned() {
    let mut continuation = l(72, 37, 668, "や記号付きのラベルも翻訳されます。");
    continuation.glyphs.icon = true;
    let blocks = paragraphs(&[
        l(
            10,
            0,
            730,
            "翻訳できない場合は、続きがここに表示されます。また、",
        ),
        continuation,
    ]);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].align, TextAlign::Left);
    assert_eq!(blocks[0].line_spacing, Some(37.0));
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
    assert_eq!(ctc_decode(&probs, 3, &chars).0, "aab");
    assert!(ctc_decode(&[0.3, 0.4, 0.3], 3, &["", "a", "b"]).1 < TEXT_SCORE);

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

#[tokio::test]
async fn runtime_auto_unloads_after_idle_timeout_and_on_explicit_unload() {
    let cache = IdleCache::new(Duration::from_millis(40));
    let loaded = cache
        .get_or_load(|_| false, || Ok("loaded-engine".to_string()))
        .unwrap();
    assert_eq!(loaded.as_str(), "loaded-engine");
    assert!(cache.is_loaded());

    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(!cache.is_loaded());

    let _ = cache
        .get_or_load(|_| false, || Ok("reloaded".to_string()))
        .unwrap();
    assert!(cache.is_loaded());
    cache.unload();
    assert!(!cache.is_loaded());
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
