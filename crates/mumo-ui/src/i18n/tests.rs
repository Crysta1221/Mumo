use super::*;

#[test]
fn positional_and_named_formatting() {
    assert_eq!(
        format_positional("v{} ({})", &[&"1.2.3", &42]),
        "v1.2.3 (42)"
    );
    assert_eq!(
        format_named(
            "{done}/{total} ({percent}%)",
            &[("done", &3), ("total", &10), ("percent", &30)]
        ),
        "3/10 (30%)"
    );
}

#[test]
fn locale_tags_match_parent_catalogs() {
    assert_eq!(locale_index(" EN-Latn-US "), locale_index("en"));
    assert_eq!(locale_index("ja_JP.UTF-8@calendar"), locale_index("ja"));
    assert_eq!(locale_index("unknown-US"), None);
}

#[test]
fn locale_switching_and_fallback() {
    assert!(locales().iter().any(|m| m.id == "ja" && m.name == "日本語"));
    assert!(
        locales()
            .iter()
            .any(|m| m.id == "en" && m.name == "English")
    );
    assert!(set_locale("en"));
    assert_eq!(current_locale_id(), "en");
    assert_eq!(
        ui_text!("settings.general.ui_language.label"),
        "Display Language"
    );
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

#[test]
fn provider_locale_key_resolves_in_a_const_and_has_a_string_label() {
    const KEY: usize = ui_key!("settings.providers.auth_mode.protocol_default");
    assert_eq!(KEYS[KEY], "settings.providers.auth_mode.protocol_default");
    let label: fn() -> &'static str = || ui_text!("settings.providers.auth_mode.protocol_default");
    assert!(!label().is_empty());
}
