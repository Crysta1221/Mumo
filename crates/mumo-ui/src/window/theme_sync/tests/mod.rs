use super::*;
use mumo_core::theme::PRESETS;

#[test]
fn selection_keeps_text_readable_and_distinct_from_preset_surfaces() {
    for preset in PRESETS {
        for scheme in [ColorScheme::Light, ColorScheme::Dark] {
            let palette = preset.palette(scheme);
            let selection = text_selection_color(&palette);
            for (background, text) in selection_surfaces(&palette) {
                let selected = composite_selection(background, selection);
                assert!(
                    contrast_ratio(background, selected) >= 1.6,
                    "{} {scheme:?}",
                    preset.name
                );
                assert!(
                    contrast_ratio(text, selected) >= 4.5,
                    "{} {scheme:?}",
                    preset.name
                );
            }
        }
    }
}

#[test]
fn selection_uses_a_visible_tint_when_primary_matches_the_background() {
    let mut palette = PRESETS[0].palette(ColorScheme::Dark);
    palette.primary = palette.input_background;
    let selected = composite_selection(palette.input_background, text_selection_color(&palette));
    assert!(contrast_ratio(palette.input_background, selected) >= 1.6);
    assert!(contrast_ratio(palette.foreground, selected) >= 4.5);
}
