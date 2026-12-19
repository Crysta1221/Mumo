use super::static_headline_for_locale;

#[test]
fn picks_japanese_headline_for_ja_locale() {
    let h = static_headline_for_locale("ja");
    assert_eq!(h.flag, "jp");
    assert_eq!(h.text, "どこから始めますか？");
}

#[test]
fn picks_english_headline_for_en_and_unknown_locales() {
    let en = static_headline_for_locale("en");
    assert_eq!(en.flag, "us");
    assert_eq!(en.text, "Where should we start?");

    let unknown = static_headline_for_locale("xx");
    assert_eq!(unknown.flag, "us");
}
