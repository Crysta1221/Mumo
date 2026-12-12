// These values are used by existing settings files and saved turns.
pub const NATURAL: &str = "自然";
pub const LITERAL: &str = "直訳";
pub const CONCISE: &str = "簡潔";
pub const STANDARD: &str = "標準";
pub const DETAILED: &str = "詳しく";
pub const ENABLED: &str = "あり";
pub const DISABLED: &str = "なし";
pub const MULTIPLE: &str = "複数案";
pub const CORRECTION: &str = "添削";
pub const EXPLAIN: &str = "解説";
pub const DRILL: &str = "特訓";
pub const BEGINNER: &str = "初級";
pub const INTERMEDIATE: &str = "中級";
pub const ADVANCED: &str = "上級";
pub const DEFAULT_JAPANESE_FORM: &str = "お任せ";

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
