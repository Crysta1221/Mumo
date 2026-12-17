pub use mumo_core::storage::config::values::*;
use mumo_core::style::AUTO_STYLE;

// Keep presentation separate so a translated label can never become a saved value.
pub fn label(value: &str) -> &str {
    match value {
        NATURAL => ui_text!("preferences.natural"),
        LITERAL => ui_text!("preferences.literal"),
        CONCISE => ui_text!("preferences.concise"),
        STANDARD => ui_text!("preferences.standard"),
        DETAILED => ui_text!("preferences.detailed"),
        ENABLED => ui_text!("preferences.enabled"),
        DISABLED => ui_text!("preferences.disabled"),
        MULTIPLE => ui_text!("preferences.multiple"),
        CORRECTION => ui_text!("preferences.correction"),
        EXPLAIN => ui_text!("preferences.explain"),
        DRILL => ui_text!("preferences.drill"),
        BEGINNER => ui_text!("preferences.beginner"),
        INTERMEDIATE => ui_text!("preferences.intermediate"),
        ADVANCED => ui_text!("preferences.advanced"),
        DEFAULT_JAPANESE_FORM => ui_text!("preferences.default_japanese_form"),
        "常体" => ui_text!("writing_styles.plain_form"),
        "丁寧体" => ui_text!("writing_styles.polite_form"),
        _ => value,
    }
}

pub fn theme_label(preset: &mumo_core::theme::ThemePreset) -> &'static str {
    match preset.id {
        "space" => ui_text!("settings.appearance.preset.space"),
        "washi" => ui_text!("settings.appearance.preset.washi"),
        "grove" => ui_text!("settings.appearance.preset.grove"),
        "ocean" => ui_text!("settings.appearance.preset.ocean"),
        "ember" => ui_text!("settings.appearance.preset.ember"),
        "iris" => ui_text!("settings.appearance.preset.iris"),
        _ => preset.name,
    }
}

pub fn style_label(name: &str) -> &str {
    style_presentation(name).map_or(name, |(label, _)| label)
}

pub fn style_presentation(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        AUTO_STYLE => (
            ui_text!("writing_styles.auto.name"),
            ui_text!("writing_styles.auto.description"),
        ),
        "フォーマル" => (
            ui_text!("writing_styles.formal.name"),
            ui_text!("writing_styles.formal.description"),
        ),
        "ビジネス" => (
            ui_text!("writing_styles.business.name"),
            ui_text!("writing_styles.business.description"),
        ),
        "お客様向け" => (
            ui_text!("writing_styles.support.name"),
            ui_text!("writing_styles.support.description"),
        ),
        "カジュアル" => (
            ui_text!("writing_styles.casual.name"),
            ui_text!("writing_styles.casual.description"),
        ),
        "SNS・チャット" => (
            ui_text!("writing_styles.chat.name"),
            ui_text!("writing_styles.chat.description"),
        ),
        "学術・論文" => (
            ui_text!("writing_styles.academic.name"),
            ui_text!("writing_styles.academic.description"),
        ),
        "技術文書" => (
            ui_text!("writing_styles.technical.name"),
            ui_text!("writing_styles.technical.description"),
        ),
        "やさしい言葉" => (
            ui_text!("writing_styles.plain.name"),
            ui_text!("writing_styles.plain.description"),
        ),
        _ => return None,
    })
}

#[test]
fn style_labels_cover_presets_and_preserve_custom_names() {
    for preset in mumo_core::style::PRESET_STYLES {
        let (label, description) = style_presentation(preset.name).expect("missing preset");
        assert!(!label.is_empty() && !description.is_empty());
    }
    assert_eq!(style_label("My style"), "My style");
    assert_eq!(style_label("常体"), "常体");
}
