use super::*;
#[test]
fn aligns_insertions_and_replacements() {
    let lines = Lines::new("a\r\nb\r\nc", "a\nx\nb\ny");
    assert_eq!(
        lines.rows,
        vec![
            (Some(0), Some(0)),
            (None, Some(1)),
            (Some(1), Some(2)),
            (Some(2), Some(3))
        ]
    );
}
