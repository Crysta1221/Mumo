use super::*;

#[test]
fn bold_offsets_follow_trimmed_whitespace_and_surrogate_pairs() {
    let (plain, spans) = parse_inline_bold(" A\t<b>😀\r\n  文</b> B");
    assert_eq!(
        map_bold_ranges_utf16(&plain, &spans, "A\n😀\n文 B"),
        [(2, 2), (5, 1)]
    );
}
