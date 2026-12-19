use super::*;

#[test]
fn chinese_script_precedes_region() {
    for (tag, expected) in [
        ("zh-Hans-HK", "zh-Hans"),
        ("zh-Hant-CN", "zh-Hant"),
        ("zh-HK", "zh-Hant"),
    ] {
        assert_eq!(language_of_tag(tag).unwrap().code, expected);
    }
}
