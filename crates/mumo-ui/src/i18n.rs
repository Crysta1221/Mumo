use std::fmt::{Display, Write as _};
use std::sync::atomic::{AtomicUsize, Ordering};

use mumo_core::{
    language::{Language, find_language},
    storage::SettingsFile,
};

include!(concat!(env!("OUT_DIR"), "/ui_text.rs"));

// Keep the macros in normal source so IDEs can resolve their signatures even
// while the build script's generated locale tables are being refreshed.
#[macro_export]
macro_rules! ui_key {
    ($key:expr) => {{
        const KEY: usize = $crate::i18n::resolve_key($key);
        KEY
    }};
}

#[macro_export]
macro_rules! ui_text {
    ($key:expr) => {
        $crate::i18n::lookup($crate::ui_key!($key))
    };
}

/// Resolves a localization key at compile time against the sorted catalog.
pub const fn resolve_key(key: &str) -> usize {
    let key_bytes = key.as_bytes();
    let mut lo = 0usize;
    let mut hi = KEYS.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let mid_bytes = KEYS[mid].as_bytes();
        let min_len = if key_bytes.len() < mid_bytes.len() {
            key_bytes.len()
        } else {
            mid_bytes.len()
        };
        let mut i = 0usize;
        let mut cmp = 0i8;
        while i < min_len {
            if key_bytes[i] < mid_bytes[i] {
                cmp = -1;
                break;
            } else if key_bytes[i] > mid_bytes[i] {
                cmp = 1;
                break;
            }
            i += 1;
        }
        if cmp == 0 {
            if key_bytes.len() < mid_bytes.len() {
                cmp = -1;
            } else if key_bytes.len() > mid_bytes.len() {
                cmp = 1;
            }
        }
        if cmp == 0 {
            return mid;
        } else if cmp < 0 {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    panic!("unknown UI translation key")
}

#[macro_export]
macro_rules! ui_fmt {
    ($key:expr, $($name:ident = $val:expr),+ $(,)?) => {{
        $crate::i18n::format_named(
            $crate::ui_text!($key),
            &[$((stringify!($name), &$val as &dyn ::std::fmt::Display)),+],
        )
    }};
    ($key:expr, $($val:expr),+ $(,)?) => {{
        $crate::i18n::format_positional(
            $crate::ui_text!($key),
            &[$(&$val as &dyn ::std::fmt::Display),+],
        )
    }};
}

static ACTIVE_LOCALE: AtomicUsize = AtomicUsize::new(DEFAULT_LOCALE_INDEX);

/// Returns all compiled UI locales (ID and display name from `locale.json`).
pub fn locales() -> &'static [LocaleMeta] {
    LOCALES
}

/// Returns the active locale ID (for example `"ja"` or `"en"`).
pub fn current_locale_id() -> &'static str {
    let index = ACTIVE_LOCALE.load(Ordering::Relaxed);
    LOCALES.get(index).unwrap_or(&LOCALES[0]).id
}

fn locale_index(tag: &str) -> Option<usize> {
    let normalized = tag.trim().split(['.', '@']).next()?.replace('_', "-");
    let mut candidate = normalized.as_str();
    loop {
        if let Some(index) = LOCALES
            .iter()
            .position(|meta| meta.id.eq_ignore_ascii_case(candidate))
        {
            return Some(index);
        }
        candidate = candidate.rsplit_once('-')?.0;
    }
}

/// Switches the active UI locale, falling back to the base catalog.
pub fn set_locale(id: &str) -> bool {
    let index = locale_index(id);
    ACTIVE_LOCALE.store(index.unwrap_or(0), Ordering::Relaxed);
    index.is_some()
}

/// Prefer an explicit setting, then environment overrides and the OS language list.
pub fn locale_from_settings(settings: &SettingsFile) -> &'static str {
    let index = settings
        .extra
        .get("uiLocale")
        .and_then(|v| v.as_str())
        .and_then(locale_index)
        .or_else(|| {
            std::env::var("MUMO_UI_LOCALE")
                .ok()
                .as_deref()
                .and_then(locale_index)
        })
        .or_else(|| option_env!("MUMO_UI_LOCALE").and_then(locale_index))
        .or_else(|| sys_locale::get_locales().find_map(|tag| locale_index(&tag)))
        .or_else(|| locale_index("en"))
        .unwrap_or(DEFAULT_LOCALE_INDEX);
    LOCALES[index].id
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
    TABLES.get(locale).unwrap_or(&TABLES[0])[index]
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
mod tests;

#[cfg(test)]
#[test]
fn provider_locale_key_resolves_in_a_const_and_has_a_string_label() {
    const KEY: usize = ui_key!("settings.providers.auth_mode.protocol_default");
    assert_eq!(KEYS[KEY], "settings.providers.auth_mode.protocol_default");
    let label: fn() -> &'static str = || ui_text!("settings.providers.auth_mode.protocol_default");
    assert!(!label().is_empty());
}
