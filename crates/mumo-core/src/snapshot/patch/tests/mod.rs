use unicode_segmentation::UnicodeSegmentation;

use super::{layout::pieces_to_break, *};

const WHITE: [u8; 3] = [255, 255, 255];
const BLACK: [u8; 3] = [0, 0, 0];

fn canvas(w: usize, h: usize, color: [u8; 3]) -> Vec<u8> {
    (0..w * h)
        .flat_map(|_| [color[0], color[1], color[2], 0])
        .collect()
}

fn paint(
    img: &mut [u8],
    w: usize,
    (x0, y0, x1, y1): (usize, usize, usize, usize),
    color: [u8; 3],
    step: usize,
) {
    for y in y0..y1 {
        for x in (x0..x1).step_by(step) {
            img[(y * w + x) * 4..][..3].copy_from_slice(&color);
        }
    }
}

#[test]
fn samples_bg_fg_and_detects_picture_and_bold_stems() {
    let mut img = canvas(200, 100, [0x10, 0x20, 0x30]);
    paint(&mut img, 200, (50, 40, 150, 60), [0xF0, 0xE0, 0xD0], 3);
    let g = glyphs(&img, 200, 100, (30, 20, 150, 60), Some("word")).unwrap();
    assert_eq!((g.bg, g.fg), ([0x10, 0x20, 0x30], [0xF0, 0xE0, 0xD0]));
    assert_eq!((g.x, g.y, g.w, g.h), (50, 40, 100, 20));
    assert!(!g.picture);

    for stem in [1, 2] {
        let mut bold_img = canvas(80, 28, WHITE);
        for x in (8..72).step_by(10) {
            paint(&mut bold_img, 80, (x, 7, x + stem + 2, 21), [128; 3], 1);
            paint(&mut bold_img, 80, (x + 1, 8, x + stem + 1, 20), BLACK, 1);
        }
        let g = glyphs(&bold_img, 80, 28, (0, 0, 80, 28), None).unwrap();
        assert!(!g.picture);
        assert_eq!(g.bold(), stem == 2);
    }
}

#[test]
fn trims_vertical_rules_and_leading_icons() {
    let mut img = canvas(200, 40, WHITE);
    paint(&mut img, 200, (2, 0, 3, 40), BLACK, 1);
    paint(&mut img, 200, (8, 8, 24, 30), BLACK, 1);
    paint(&mut img, 200, (40, 14, 180, 26), BLACK, 3);
    let g = glyphs(&img, 200, 40, (0, 0, 200, 40), Some("Projects")).unwrap();
    assert_eq!((g.x, g.y, g.h, g.icon), (40, 14, 12, true));
}

#[test]
fn samples_faint_colored_strokes_without_using_a_stray_pixel() {
    let mut img = canvas(100, 30, [40, 40, 40]);
    paint(&mut img, 100, (16, 8, 86, 22), [52, 67, 53], 4);
    paint(&mut img, 100, (24, 14, 25, 15), [255, 0, 0], 1);

    let g = glyphs(&img, 100, 30, (0, 0, 100, 30), None).unwrap();
    assert_eq!(g.bg, [40, 40, 40]);
    assert_eq!(g.fg, [52, 67, 53]);
    assert_eq!((g.x, g.y, g.w, g.h), (16, 8, 69, 14));
}

#[test]
fn split_at_gaps_separates_wide_menu_items_but_keeps_normal_prose() {
    let mut menu = canvas(300, 40, WHITE);
    paint(&mut menu, 300, (10, 12, 46, 28), BLACK, 3);
    paint(&mut menu, 300, (120, 12, 160, 28), BLACK, 3);
    paint(&mut menu, 300, (235, 12, 280, 28), BLACK, 3);
    let pieces = split_at_gaps(&menu, 300, 40, (0, 0, 300, 40), "File Edit View");
    assert_eq!(pieces.len(), 3, "{pieces:?}");

    let mut prose = canvas(200, 40, WHITE);
    paint(&mut prose, 200, (10, 12, 50, 28), BLACK, 3);
    paint(&mut prose, 200, (56, 12, 96, 28), BLACK, 3);
    paint(&mut prose, 200, (102, 12, 145, 28), BLACK, 3);
    let kept = split_at_gaps(&prose, 200, 40, (0, 0, 200, 40), "Save your work");
    assert_eq!(kept.len(), 1, "{kept:?}");
}

#[test]
fn measures_adjacent_free_space_for_one_line_and_paragraphs() {
    let mut img = canvas(300, 60, WHITE);
    paint(&mut img, 300, (10, 10, 61, 30), BLACK, 3);
    paint(&mut img, 300, (200, 0, 201, 60), BLACK, 1);
    let g = glyphs(&img, 300, 60, (5, 5, 100, 30), Some("word")).unwrap();
    let mut block = Block {
        glyphs: g,
        lines: 1,
        line_spacing: None,
        em: 20.0,
        weight: 400,
        family: FontFamily::Sans,
        italic: false,
        align: TextAlign::Left,
        text: "x".into(),
    };
    let single = Patch::new(&img, 300, 60, &block, "訳".into());
    assert_eq!(single.max_w, 190);
    assert_eq!(single.y + single.max_h, 58);
    block.lines = 2;
    let p = Patch::new(&img, 300, 60, &block, "訳".into());
    assert_eq!(p.max_w, p.w + p.w / 2);
}

#[test]
fn picture_without_confirmed_ink_does_not_create_an_opaque_backdrop() {
    let (w, h) = (40usize, 20usize);
    let mut img = canvas(w, h, WHITE);
    for p in img.chunks_mut(4) {
        p.copy_from_slice(&[255, 0, 255, 255]);
    }
    let b = paint_out_letters(&img, w, h, (5, 5, 20, 10), [255; 3]);
    assert!(b.bgra.is_empty());
    assert_ne!(colorref([255, 0, 255]), KEY_COLOR);
}

#[test]
fn japanese_kinsoku_breaks_between_bunsetsu_and_wraps_cleanly() {
    assert_eq!(
        pieces_to_break("ウェブ向けプロジェクト"),
        ["ウェブ", "向け", "プロジェクト"]
    );
    assert_eq!(
        pieces_to_break("設定を保存してください。"),
        ["設定を", "保存してください。"]
    );
    assert_eq!(
        pieces_to_break("Save your work"),
        ["Save ", "your ", "work"]
    );
    assert_eq!(
        pieces_to_break("ページ（project.microsoft.com）で確認、それから"),
        [
            "ページ",
            "（project.microsoft.com）で",
            "確認、",
            "それから"
        ]
    );

    let wrapped = wrap_lines_with("設定を保存してください。", 150, |s| {
        s.chars().count() as i32 * 16
    });
    assert_eq!(wrapped, "設定を\n保存してください。");
}

fn measure(font_size: f32, max_w: i32, text: &str) -> Option<TextLayout> {
    let char_w = |s: &str| {
        s.graphemes(true)
            .map(|cluster| {
                let base = if cluster.is_ascii() {
                    font_size * 0.6
                } else {
                    font_size
                };
                base.round().max(1.0) as i32
            })
            .sum::<i32>()
    };
    let text = wrap_lines_with(text, max_w, char_w);
    let width = text.lines().map(char_w).max().unwrap_or(0);
    let ink_height = (text.lines().count() as f32 * (font_size + 2.0)).ceil() as i32;
    Some(TextLayout {
        text,
        width,
        ink_height,
    })
}

#[test]
fn fit_uses_blank_space_at_source_size() {
    // Stage 1: single line spreads horizontally into max_w.
    let mut p = Patch {
        w: 60,
        max_w: 220,
        h: 22,
        em: 16.0,
        one_line: true,
        text: "設定を保存する".into(),
        ..Patch::status("", 60)
    };
    fit_patch(&mut p, 16.0, 16.0, measure);
    assert_eq!(p.font_size, 16.0);
    assert!(p.w > 60);
    assert!(p.text_h <= p.h);

    // A paragraph grows vertically into max_h.
    let mut para = Patch {
        w: 120,
        max_w: 120,
        h: 40,
        max_h: 110,
        em: 16.0,
        one_line: false,
        text: "ツール呼び出しにより、モデルは予測可能な形式で返します。".into(),
        ..Patch::status("", 120)
    };
    fit_patch(&mut para, 16.0, 16.0, measure);
    assert_eq!(para.font_size, 16.0);
    assert!(para.h > 40);
    assert!(para.text_h <= para.h);
}

#[test]
fn a_diagonal_neighbor_limits_only_the_wider_layout() {
    let heading = Patch {
        x: 10,
        y: 10,
        w: 40,
        h: 20,
        max_w: 90,
        max_h: 70,
        em: 16.0,
        ..Patch::status("Title", 40)
    };
    let neighbor = Patch {
        x: 60,
        y: 45,
        w: 40,
        h: 20,
        max_w: 40,
        ..Patch::status("", 40)
    };
    let mut patches = [heading, neighbor];
    limit_growth_to_neighbors(&mut patches);
    let heading = &mut patches[0];
    assert_eq!(heading.max_h, 70);
    assert_eq!(heading.max_wide_h, Some(35));
    fit_patch(heading, 16.0, 16.0, |_, width, _| {
        Some(TextLayout {
            text: "first\nsecond\nthird".into(),
            width,
            ink_height: 45,
        })
    });
    assert_eq!((heading.w, heading.h, heading.font_size), (40, 45, 16.0));
    assert!(!patches[0].overlaps(&patches[1]));
}

#[test]
fn single_line_label_wraps_without_stretching_the_face() {
    let mut patch = Patch {
        w: 110,
        h: 24,
        max_h: 50,
        em: 20.0,
        one_line: true,
        ..Patch::status("Translation", 110)
    };
    fit_patch(&mut patch, 20.0, 20.0, measure);
    assert_eq!(patch.font_size, 20.0);
    assert_eq!(patch.h, 44);
    assert_eq!(patch.rendered, "Translati\non");
}

#[test]
fn wraps_oversized_text_without_breaking_graphemes_or_leading_with_punctuation() {
    let width_of = |s: &str| s.graphemes(true).count() as i32;
    assert_eq!(
        wrap_lines_with("アンチエイリアス、", 5, width_of),
        "アンチエイ\nリアス、"
    );
    assert_eq!(
        wrap_lines_with("ab e\u{301}z", 3, width_of),
        "ab\ne\u{301}z"
    );
    let text = "a 👩‍💻b";
    assert_eq!(wrap_lines_with(text, 2, width_of), "a\n👩‍💻b");
}

#[test]
fn width_and_height_expansion_cannot_cover_a_busy_corner() {
    let mut img = canvas(300, 100, WHITE);
    paint(&mut img, 300, (10, 10, 61, 26), BLACK, 3);
    paint(&mut img, 300, (85, 45, 170, 69), BLACK, 1);
    let glyphs = glyphs(&img, 300, 100, (7, 8, 70, 23), Some("Save")).unwrap();
    let block = Block {
        glyphs,
        lines: 1,
        line_spacing: None,
        em: 18.0,
        weight: 400,
        family: FontFamily::Sans,
        italic: false,
        align: TextAlign::Left,
        text: "Save".into(),
    };
    let patch = Patch::new(&img, 300, 100, &block, "保存する".into());

    assert!(patch.max_w > 170 - patch.x);
    assert_eq!(patch.y + patch.max_h, 98);
    assert_eq!(patch.y + patch.max_wide_h.unwrap(), 43);
}

#[test]
fn centered_and_right_aligned_patches_expand_without_drifting() {
    let img = canvas(300, 80, WHITE);
    let base_glyphs = Glyphs {
        x: 120,
        y: 20,
        w: 60,
        h: 20,
        letters: 20,
        bg: [255; 3],
        fg: [0; 3],
        stem: 2,
        family: FontFamily::Sans,
        italic: false,
        icon: false,
        picture: false,
    };
    let centered_block = Block {
        glyphs: base_glyphs,
        lines: 1,
        line_spacing: None,
        em: 16.0,
        weight: 400,
        family: FontFamily::Sans,
        italic: false,
        align: TextAlign::Center,
        text: "Save".into(),
    };
    let mut centered = Patch::new(&img, 300, 80, &centered_block, "設定を保存する".into());
    assert!(centered.min_x < centered.x);
    fit_patch(&mut centered, 16.0, 16.0, measure);
    assert_eq!(centered.x + centered.w / 2, 150);

    let right_block = Block {
        align: TextAlign::Right,
        ..centered_block
    };
    let mut right = Patch::new(&img, 300, 80, &right_block, "設定を保存する".into());
    let orig_right = right.x + right.w;
    fit_patch(&mut right, 16.0, 16.0, measure);
    assert_eq!(right.x + right.w, orig_right);
}

#[test]
fn crowded_overlay_preserves_the_source_size_and_keeps_the_full_text() {
    let text = "翻訳テキストを保存する";
    let mut p = Patch {
        x: 10,
        y: 10,
        w: 60,
        h: 40,
        max_h: 40,
        em: 28.0,
        text: text.into(),
        ..Patch::status("", 60)
    };
    fit_patch(&mut p, 28.0, 28.0, measure);
    assert_eq!(p.font_size, 28.0);
    assert_eq!(p.h, 40);
    assert!(p.rendered.is_empty());
    assert_eq!(p.text, text);
}

#[test]
fn a_refit_without_room_for_readable_text_clears_the_overlay() {
    let mut patch = Patch {
        h: 22,
        em: 20.0,
        ..Patch::status("全文は残る", 120)
    };
    fit_patch(&mut patch, 20.0, 20.0, measure);
    assert_eq!(patch.rendered, patch.text);

    patch.w = 8;
    patch.max_w = 8;
    fit_patch(&mut patch, 20.0, 20.0, measure);
    assert!(patch.rendered.is_empty());
    assert_eq!(patch.text, "全文は残る");
}

#[test]
fn detects_bold_serif_and_italic_styles() {
    let mut p = Patch {
        x: 10,
        y: 10,
        h: 70,
        ..Patch::status("first line", 60)
    };
    // High-DPI regular stem (4px at letters=28) is not bold; genuinely thick stem (7px) is bold.
    let regular_200 = Glyphs {
        x: 0,
        y: 0,
        w: 100,
        h: 28,
        letters: 28,
        bg: [255; 3],
        fg: [0; 3],
        stem: 4,
        family: FontFamily::Sans,
        italic: false,
        icon: false,
        picture: false,
    };
    assert!(!regular_200.bold());
    assert_eq!(regular_200.weight(), 400);
    let bold_200 = Glyphs {
        stem: 7,
        ..regular_200
    };
    assert!(bold_200.bold());
    assert_eq!(bold_200.weight(), 700);

    // Synthetic upright sans vs flared serif stems.
    let mut sans_img = canvas(100, 32, WHITE);
    let mut serif_img = canvas(100, 32, WHITE);
    for &sx in &[12usize, 30, 48, 66] {
        paint(&mut sans_img, 100, (sx, 6, sx + 3, 24), BLACK, 1);
        paint(&mut serif_img, 100, (sx, 6, sx + 3, 24), BLACK, 1);
        paint(&mut serif_img, 100, (sx - 2, 22, sx + 5, 24), BLACK, 1);
        paint(&mut serif_img, 100, (sx - 2, 6, sx + 5, 8), BLACK, 1);
    }
    assert_eq!(
        glyphs(&sans_img, 100, 32, (0, 0, 100, 32), None)
            .unwrap()
            .family,
        FontFamily::Sans
    );
    assert_eq!(
        glyphs(&serif_img, 100, 32, (0, 0, 100, 32), None)
            .unwrap()
            .family,
        FontFamily::Serif
    );

    // Long crossbars and squared counters in Gothic text are not serifs.
    let mut gothic_img = canvas(100, 32, WHITE);
    for x in [8, 29, 52, 75] {
        paint(&mut gothic_img, 100, (x, 6, x + 14, 8), BLACK, 1);
        paint(&mut gothic_img, 100, (x, 22, x + 14, 24), BLACK, 1);
        paint(&mut gothic_img, 100, (x, 8, x + 2, 22), BLACK, 1);
        paint(&mut gothic_img, 100, (x + 12, 8, x + 14, 22), BLACK, 1);
    }
    assert_eq!(
        glyphs(&gothic_img, 100, 32, (0, 0, 100, 32), Some("国回日目"))
            .unwrap()
            .family,
        FontFamily::Sans
    );

    // Synthetic forward-slanted italic strokes vs upright strokes.
    let mut italic_img = canvas(100, 32, WHITE);
    for &sx in &[16usize, 34, 52, 70] {
        for y in 6..24 {
            let x = sx + (24 - y) / 3;
            paint(&mut italic_img, 100, (x, y, x + 2, y + 1), BLACK, 1);
        }
    }
    assert!(
        glyphs(&italic_img, 100, 32, (0, 0, 100, 32), None)
            .unwrap()
            .italic
    );
    assert!(
        !glyphs(&sans_img, 100, 32, (0, 0, 100, 32), None)
            .unwrap()
            .italic
    );

    // A clamped picture patch must not fall back to a solid fill.
    let backdrop = Arc::new(Backdrop {
        w: 60,
        h: 24,
        bgra: vec![0; 60 * 24 * 4],
    });
    p.backdrop = Some(backdrop);
    let neighbor = Patch {
        x: 10,
        y: 60,
        w: 60,
        h: 24,
        ..Patch::status("下", 60)
    };
    let mut patches = vec![p, neighbor];
    assert!(patches[0].overlaps(&patches[1]));
    let clamped = resolve_overlaps(&mut patches);
    assert_eq!(clamped, vec![0]);
    assert!(!patches[0].overlaps(&patches[1]));
    assert_eq!(patches[0].y + patches[0].h, patches[1].y);
    assert!(patches[0].backdrop.is_some());
    fit_patch(&mut patches[0], 20.0, 20.0, |_, _, _| {
        panic!("picture repair was clipped")
    });
    assert!(patches[0].rendered.is_empty());
}

#[test]
fn picture_repair_keeps_background_detail_and_ignores_connected_scenery() {
    let (w, h) = (30, 20);
    let base = [10, 25, 40];
    let stripe = [95, 65, 30];
    let mut img = canvas(w, h, base);
    paint(&mut img, w, (10, 0, 12, h), stripe, 1);
    paint(&mut img, w, (9, 7, 13, 11), WHITE, 1);
    // A white object crosses the repair boundary and is not part of the glyph.
    paint(&mut img, w, (20, 6, 28, 12), WHITE, 1);

    let (x, y, bw, bh) = (6, 4, 17, 12);
    let b = paint_out_letters(&img, w, h, (x, y, bw, bh), [255; 3]);
    assert_eq!(b.bgra.len(), bw * bh * 4);
    for (i, &p) in b.bgra.as_chunks::<4>().0.iter().enumerate() {
        let (col, row) = (x + i % bw, y + i / bw);
        if (9..13).contains(&col) && (7..11).contains(&row) {
            let expected = if (10..12).contains(&col) {
                stripe
            } else {
                base
            };
            assert_eq!(p, [expected[0], expected[1], expected[2], 255]);
        } else {
            assert_eq!(p, [0, 0, 0, 0]);
        }
    }
}

#[test]
fn picture_repair_leaves_source_visible_at_an_ambiguous_edge() {
    let (w, h) = (20, 20);
    let mut img = canvas(w, h, [15; 3]);
    paint(&mut img, w, (0, 10, w, h), [65; 3], 1);
    paint(&mut img, w, (10, 0, w, h), [125; 3], 1);
    paint(&mut img, w, (9, 9, 11, 11), WHITE, 1);
    let b = paint_out_letters(&img, w, h, (6, 6, 8, 8), [255; 3]);
    assert!(b.bgra.is_empty());
}
