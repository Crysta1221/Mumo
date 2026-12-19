use std::sync::Arc;

use super::*;
use crate::snapshot::patch::SourceInk;

#[test]
fn fits_visible_glyphs_even_when_the_line_box_is_taller_than_the_capture() {
    let mut renderer = DWriteRenderer::new().expect("DirectWrite renderer");
    let mut patch = Patch::status("SAVE", 160);
    patch.em = 28.0;
    patch.h = 24;
    patch.max_h = 24;
    renderer.fit_patch(&mut patch, 96);
    assert_eq!(patch.rendered, patch.text);
    assert_eq!(patch.font_size, 28.0);
    assert_eq!(patch.h, 24);
}

#[test]
fn matches_source_ink_size_and_reuses_it_for_retranslation() {
    let mut renderer = DWriteRenderer::new().expect("DirectWrite renderer");
    let font_index = renderer.families.candidates(FontFamily::Sans, false)[0];
    let source = "Display settings";
    let (layout, metrics) = renderer
        .create_layout(
            TextStyle {
                font_size: 20.0,
                line_spacing: None,
                font_index,
                weight: 400,
                italic: false,
            },
            TextAlign::Left,
            300.0,
            40.0,
            source,
        )
        .expect("reference layout");
    let ink = unsafe { layout.GetOverhangMetrics() }.expect("reference ink");
    let source_ink = Arc::new(SourceInk {
        width: (metrics.layoutWidth + ink.left + ink.right).round() as i32,
        height: (metrics.layoutHeight + ink.top + ink.bottom).round() as i32,
        font_match: Default::default(),
    });
    let mut patch = Patch::status("Screen settings", 300);
    patch.h = 38;
    patch.em = 18.0;
    patch.source = source.into();
    patch.source_ink = Some(source_ink.clone());
    let mut retranslated = patch.clone();

    renderer.fit_patch(&mut patch, 96);
    assert_eq!(patch.font_index, font_index);
    assert!((patch.font_size - 20.0).abs() < 1.0);
    assert_eq!(
        source_ink.font_match.get(),
        Some(&(font_index, patch.font_size))
    );

    retranslated.text = "Display preferences".into();
    renderer.fit_patch(&mut retranslated, 96);
    assert_eq!(retranslated.font_size, patch.font_size);
    assert_eq!(retranslated.font_index, patch.font_index);
}

#[test]
fn parses_inline_bold_tags_into_clean_rendered_text_and_bold_ranges() {
    let mut renderer = DWriteRenderer::new().expect("DirectWrite renderer");
    let mut patch = Patch::status("Click <b>Save</b> now", 240);
    patch.em = 16.0;
    patch.h = 28;
    patch.max_h = 28;
    renderer.fit_patch(&mut patch, 96);
    assert_eq!(patch.rendered, "Click Save now");
    assert_eq!(patch.bold_ranges, vec![(6, 4)]);
}

#[test]
fn truncates_tight_single_line_label_with_ellipsis_instead_of_dropping() {
    let mut renderer = DWriteRenderer::new().expect("DirectWrite renderer");
    let mut patch = Patch::status("非常に長い設定ボタンのラベル文字列", 48);
    patch.one_line = true;
    patch.em = 14.0;
    patch.h = 20;
    patch.max_w = 48;
    patch.max_h = 20;
    renderer.fit_patch(&mut patch, 96);
    assert!(!patch.rendered.is_empty());
    assert!(patch.rendered.ends_with('…'));
}
