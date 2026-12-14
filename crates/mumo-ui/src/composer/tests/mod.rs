use super::*;

#[test]
fn starter_chips_hide_while_draft_has_text() {
    assert!(should_show_starters(""));
    assert!(should_show_starters("   \n\t "));
    assert!(!should_show_starters("Hello"));
    assert!(!should_show_starters("翻訳したい文章"));
}
