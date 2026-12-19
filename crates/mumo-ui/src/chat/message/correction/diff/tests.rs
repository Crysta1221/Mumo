use super::*;

fn rendered(segments: &[Segment]) -> String {
    segments
        .iter()
        .filter(|s| s.kind != SegmentKind::Del)
        .map(|s| s.text.as_str())
        .collect()
}

#[test]
fn identical_text_is_a_single_equal_segment() {
    assert_eq!(
        compute_word_diff("hello", "hello"),
        vec![Segment {
            kind: SegmentKind::Equal,
            text: "hello".into()
        }]
    );
    assert_eq!(compute_word_diff("", ""), Vec::new());
}

#[test]
fn a_word_swap_produces_del_and_ins() {
    let segments = compute_word_diff("I walk to school", "I run to school");
    assert_eq!(
        segments,
        vec![
            Segment {
                kind: SegmentKind::Equal,
                text: "I ".into()
            },
            Segment {
                kind: SegmentKind::Del,
                text: "walk".into()
            },
            Segment {
                kind: SegmentKind::Ins,
                text: "run".into()
            },
            Segment {
                kind: SegmentKind::Equal,
                text: " to school".into()
            },
        ]
    );
}

#[test]
fn deleted_words_skip_whitespace_but_keep_spacing() {
    // The trailing whitespace of the deletion collapses, and the equal segment keeps its leading space.
    let segments = compute_word_diff("very very big", "very big");
    assert_eq!(rendered(&segments), "very big");
    assert!(
        segments
            .iter()
            .any(|s| s.kind == SegmentKind::Del && s.text == "very")
    );
}

#[test]
fn cjk_text_diffs_by_character() {
    let segments = compute_word_diff("今日は良い天気です", "今日はいい天気です");
    assert_eq!(rendered(&segments), "今日はいい天気です");
    assert!(
        segments
            .iter()
            .any(|s| s.kind == SegmentKind::Del && s.text == "良")
    );
    assert!(
        segments
            .iter()
            .any(|s| s.kind == SegmentKind::Ins && s.text == "い")
    );
}

#[test]
fn apostrophes_and_hyphens_stay_in_the_word() {
    let segments = compute_word_diff("don't do it", "don't go it");
    assert!(
        segments
            .iter()
            .any(|s| s.kind == SegmentKind::Del && s.text == "do")
    );
    assert!(
        segments
            .iter()
            .any(|s| s.kind == SegmentKind::Ins && s.text == "go")
    );
}

#[test]
fn reconstructing_the_target_always_works() {
    for (source, target) in [
        ("The cat sat on the mat.", "The cat is on the mat."),
        ("こんにちは世界", "こんばんは世界"),
        ("one two three", ""),
        ("", "one two three"),
        (
            "A very long sentence with many words inside",
            "A short sentence with words",
        ),
    ] {
        let segments = compute_word_diff(source, target);
        assert_eq!(rendered(&segments), target, "{source} -> {target}");
    }
}

#[test]
fn oversized_inputs_fall_back_to_full_replacement() {
    let source = "a ".repeat(700); // m * n > 200_000
    let target = "b ".repeat(700);
    let segments = compute_word_diff(&source, &target);
    assert!(segments.iter().any(|s| s.kind == SegmentKind::Del));
    assert!(
        segments
            .iter()
            .any(|s| s.kind == SegmentKind::Ins && s.text.ends_with('b'))
    );
    assert_eq!(rendered(&segments), target);
}
