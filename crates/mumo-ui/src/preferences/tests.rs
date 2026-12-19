use super::*;

#[test]
fn style_labels_cover_presets_and_preserve_custom_names() {
    for preset in mumo_core::style::PRESET_STYLES {
        let (label, description) = style_presentation(preset.name).expect("missing preset");
        assert!(!label.is_empty() && !description.is_empty());
    }
    assert_eq!(style_label("My style"), "My style");
    assert_eq!(style_label("常体"), "常体");
}
