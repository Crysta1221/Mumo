use super::*;

#[test]
fn matching_preserves_utf8_offsets_and_skips_overlapping_hits() {
    assert_eq!(match_byte_ranges("aaaabAAAB", "aaab"), vec![1..5, 5..9]);
    assert_eq!(match_byte_ranges("aaaaa", "aa"), vec![0..2, 2..4]);
    assert_eq!(match_byte_ranges("犬İ猫İ", "i\u{307}"), vec![3..5, 8..10]);
    assert_eq!(first_match_byte_range("猫猫猫", " 猫 "), vec![0..3]);
    assert!(match_byte_ranges("abc", " ").is_empty());
    assert!(match_byte_ranges("a", "aa").is_empty());
}
