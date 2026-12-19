use super::*;
#[test]
fn voice_locale_matching_respects_script_and_aliases() {
    assert_eq!(voice_language_rank("zh-Hant", "zh-TW"), Some(1));
    assert_eq!(voice_language_rank("zh-Hant", "zh-CN"), None);
    assert_eq!(voice_language_rank("tl", "fil-PH"), Some(1));
    assert_eq!(voice_language_rank("en_US", "en-US"), Some(0));
    assert_eq!(voice_language_rank("ja", "en-US"), None);
}
