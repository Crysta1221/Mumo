pub use mumo_core::storage::config::values::*;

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
        _ => value,
    }
}
