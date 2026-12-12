use std::fmt::{Display, Write as _};
use std::sync::atomic::{AtomicUsize, Ordering};

use mumo_core::{
    language::{Language, find_language},
    storage::SettingsFile,
};

include!(concat!(env!("OUT_DIR"), "/ui_text.rs"));

#[macro_export]
macro_rules! ui_fmt {
    ($key:tt, $($name:ident = $val:expr),+ $(,)?) => {
        $crate::i18n::format_named(
            ui_text!($key),
            &[$((stringify!($name), &$val as &dyn ::std::fmt::Display)),+],
        )
    };
    ($key:tt, $($val:expr),+ $(,)?) => {
        $crate::i18n::format_positional(
            ui_text!($key),
            &[$(&$val as &dyn ::std::fmt::Display),+],
        )
    };
}

static ACTIVE_LOCALE: AtomicUsize = AtomicUsize::new(DEFAULT_LOCALE_INDEX);

/// Returns all compiled UI locales (ID and display name from `locale.json`).
pub fn locales() -> &'static [LocaleMeta] {
    LOCALES
}

/// Returns the active locale ID (for example `"ja"` or `"en"`).
pub fn current_locale_id() -> &'static str {
    let index = ACTIVE_LOCALE.load(Ordering::Relaxed);
    LOCALES
        .get(index)
        .unwrap_or(&LOCALES[0])
        .id
}

/// Switches the active UI locale by language tag. Falls back to the base locale when unknown.
pub fn set_locale(id: &str) -> bool {
    if let Some(index) = LOCALES
        .iter()
        .position(|meta| meta.id.eq_ignore_ascii_case(id.trim()))
    {
        ACTIVE_LOCALE.store(index, Ordering::Relaxed);
        true
    } else {
        ACTIVE_LOCALE.store(0, Ordering::Relaxed);
        false
    }
}

/// Reads `settings.extra["uiLocale"]` (defaulting to `"ja"`) and activates it.
pub fn locale_from_settings(settings: &SettingsFile) -> &'static str {
    let raw = settings
        .extra
        .get("uiLocale")
        .and_then(|v| v.as_str())
        .unwrap_or("ja");
    LOCALES
        .iter()
        .find(|meta| meta.id.eq_ignore_ascii_case(raw.trim()))
        .map(|meta| meta.id)
        .unwrap_or(LOCALES[0].id)
}

/// Applies the UI locale stored in `settings`.
pub fn apply_settings(settings: &SettingsFile) {
    let id = locale_from_settings(settings);
    set_locale(id);
}

/// Looks up a compiled message by key index in the active locale table.
#[inline]
pub fn lookup(index: usize) -> &'static str {
    let locale = ACTIVE_LOCALE.load(Ordering::Relaxed);
    TABLES
        .get(locale)
        .unwrap_or(&TABLES[0])[index]
}

/// Returns the display label of a language in the active UI locale.
pub fn language_display_name(language: &Language) -> &'static str {
    if current_locale_id().eq_ignore_ascii_case("ja") {
        language.name
    } else {
        language.english
    }
}

/// Resolves a stored canonical language name (or `AUTO_SOURCE`) to its localized label.
pub fn language_label_by_name(name: &str) -> &str {
    match find_language(name) {
        Some(language) => language_display_name(language),
        None => name,
    }
}

/// Builds search keywords covering Japanese, English, and ISO code for a language.
pub fn language_search_keywords(language: &Language) -> String {
    format!("{} {} {}", language.name, language.english, language.code)
}

/// Substitutes positional `{}` placeholders in `template`.
pub fn format_positional(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    let mut arg_index = 0;
    while let Some(pos) = rest.find("{}") {
        out.push_str(&rest[..pos]);
        if let Some(arg) = args.get(arg_index) {
            let _ = write!(out, "{arg}");
            arg_index += 1;
        } else {
            out.push_str("{}");
        }
        rest = &rest[pos + 2..];
    }
    out.push_str(rest);
    out
}

/// Substitutes named `{name}` placeholders in `template`.
pub fn format_named(template: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        if let Some(close) = after_open.find('}') {
            let key = &after_open[..close];
            if let Some((_, val)) = args.iter().find(|(k, _)| *k == key) {
                let _ = write!(out, "{val}");
            } else {
                out.push('{');
                out.push_str(key);
                out.push('}');
            }
            rest = &after_open[close + 1..];
        } else {
            out.push_str(&rest[open..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positional_and_named_formatting() {
        assert_eq!(format_positional("v{} ({})", &[&"1.2.3", &42]), "v1.2.3 (42)");
        assert_eq!(
            format_named("{done}/{total} ({percent}%)", &[("done", &3), ("total", &10), ("percent", &30)]),
            "3/10 (30%)"
        );
    }

    #[test]
    fn locale_switching_and_fallback() {
        assert!(locales().iter().any(|m| m.id == "ja" && m.name == "日本語"));
        assert!(locales().iter().any(|m| m.id == "en" && m.name == "English"));
        assert!(set_locale("en"));
        assert_eq!(current_locale_id(), "en");
        assert_eq!(ui_text!("settings.general.ui_language.label"), "Display Language");
        assert_eq!(language_label_by_name("自動判定"), "Automatic");
        assert_eq!(language_label_by_name("日本語"), "Japanese");
        assert_eq!(language_label_by_name("英語"), "English");
        assert!(set_locale("ja"));
        assert_eq!(current_locale_id(), "ja");
        assert_eq!(language_label_by_name("自動判定"), "自動判定");
        assert_eq!(language_label_by_name("日本語"), "日本語");
        assert_eq!(language_label_by_name("英語"), "英語");
        assert_eq!(ui_text!("settings.general.ui_language.label"), "表示言語");
        assert!(!set_locale("nonexistent-locale"));
        assert_eq!(current_locale_id(), "ja");
    }
}
