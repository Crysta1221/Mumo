use super::*;

#[test]
fn recognizes_phosphor_names_and_emoji_graphemes() {
    assert_eq!(
        StyleMark::parse("icon:BookOpen"),
        StyleMark::Icon("BookOpen")
    );
    assert_eq!(clean_mark(" 👩🏽‍💻 hi"), "👩🏽‍💻");
    assert_eq!(single_emoji(" 👩🏽‍💻 "), Some("👩🏽‍💻"));
    assert_eq!(single_emoji("🇯🇵"), None);
}
