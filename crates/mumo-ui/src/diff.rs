//! Word-level diff for the correction card, ported from the legacy frontend's `computeWordDiff`.

/// Which side of the diff a segment belongs to: shared text, removed from the source, or added in the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentKind {
    Equal,
    Del,
    Ins,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub kind: SegmentKind,
    pub text: String,
}

/// Word characters: ASCII alphanumerics, Latin-1 / Latin Extended, and Cyrillic.
fn is_word_char(character: char) -> bool {
    character.is_ascii_alphanumeric()
        || ('\u{00C0}'..='\u{024F}').contains(&character)
        || ('\u{0400}'..='\u{04FF}').contains(&character)
}

/// Splits text into words (keeping apostrophe and hyphen joins), whitespace runs, single CJK
/// characters, and every other character, so token-level diffing works for European and CJK text
/// alike. Non-word, non-whitespace characters (which covers CJK scripts) become one token each.
fn tokenize(text: &str) -> Vec<&str> {
    let characters: Vec<char> = text.chars().collect();
    let mut byte_of = Vec::with_capacity(characters.len() + 1);
    let mut offset = 0;
    for character in &characters {
        byte_of.push(offset);
        offset += character.len_utf8();
    }
    byte_of.push(offset);

    let mut tokens = Vec::new();
    let mut index = 0;
    while index < characters.len() {
        let start = index;
        if is_word_char(characters[index]) {
            index += 1;
            while index < characters.len() {
                let joiner = matches!(characters[index], '\'' | '\u{2019}' | '-');
                if is_word_char(characters[index]) {
                    index += 1;
                } else if joiner && index + 1 < characters.len() && is_word_char(characters[index + 1]) {
                    index += 2;
                } else {
                    break;
                }
            }
        } else if characters[index].is_whitespace() {
            while index < characters.len() && characters[index].is_whitespace() {
                index += 1;
            }
        } else {
            // CJK characters and punctuation each stand alone as a token.
            index += 1;
        }
        tokens.push(&text[byte_of[start]..byte_of[index]]);
    }
    tokens
}

/// Computes deterministic token-level diff segments. Concatenating the `Equal` and `Ins` segments
/// always reproduces `target_text`; `Del` segments are emitted per non-whitespace token.
pub fn compute_word_diff(source_text: &str, target_text: &str) -> Vec<Segment> {
    if source_text == target_text {
        return if target_text.is_empty() {
            Vec::new()
        } else {
            vec![Segment { kind: SegmentKind::Equal, text: target_text.to_owned() }]
        };
    }

    let a = tokenize(source_text);
    let b = tokenize(target_text);

    let mut prefix = 0;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }

    let mut suffix = 0;
    while suffix < a.len() - prefix
        && suffix < b.len() - prefix
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let mut segments: Vec<Segment> = Vec::new();
    let push_equal_or_ins = |kind: SegmentKind, token: &str, segments: &mut Vec<Segment>| {
        if token.is_empty() {
            return;
        }
        if let Some(last) = segments.last_mut().filter(|last| last.kind == kind) {
            last.text.push_str(token);
        } else {
            segments.push(Segment { kind, text: token.to_owned() });
        }
    };

    for token in &a[..prefix] {
        push_equal_or_ins(SegmentKind::Equal, token, &mut segments);
    }

    let mid_a = &a[prefix..a.len() - suffix];
    let mid_b = &b[prefix..b.len() - suffix];
    let m = mid_a.len();
    let n = mid_b.len();

    if m == 0 {
        for token in mid_b {
            push_equal_or_ins(SegmentKind::Ins, token, &mut segments);
        }
    } else if n == 0 {
        for token in mid_a {
            push_del(token, &mut segments);
        }
    } else if m * n <= 200_000 {
        // Longest-common-subsequence dynamic program, walked from the front afterwards.
        let stride = n + 1;
        let mut dp = vec![0u32; (m + 1) * stride];
        for i in (0..m).rev() {
            let row = i * stride;
            let next_row = (i + 1) * stride;
            for j in (0..n).rev() {
                dp[row + j] = if mid_a[i] == mid_b[j] {
                    dp[next_row + j + 1] + 1
                } else {
                    dp[next_row + j].max(dp[row + j + 1])
                };
            }
        }

        let mut i = 0;
        let mut j = 0;
        while i < m && j < n {
            if mid_a[i] == mid_b[j] {
                push_equal_or_ins(SegmentKind::Equal, mid_a[i], &mut segments);
                i += 1;
                j += 1;
            } else if dp[(i + 1) * stride + j] >= dp[i * stride + j + 1] {
                push_del(mid_a[i], &mut segments);
                i += 1;
            } else {
                push_equal_or_ins(SegmentKind::Ins, mid_b[j], &mut segments);
                j += 1;
            }
        }
        for token in &mid_a[i..] {
            push_del(token, &mut segments);
        }
        for token in &mid_b[j..] {
            push_equal_or_ins(SegmentKind::Ins, token, &mut segments);
        }
    } else {
        for token in mid_a {
            push_del(token, &mut segments);
        }
        for token in mid_b {
            push_equal_or_ins(SegmentKind::Ins, token, &mut segments);
        }
    }

    for token in &a[a.len() - suffix..] {
        push_equal_or_ins(SegmentKind::Equal, token, &mut segments);
    }
    segments
}

/// Deletions are never merged and skip whitespace-only tokens, so each removed word collapses on its own.
fn push_del(token: &str, segments: &mut Vec<Segment>) {
    if token.trim().is_empty() {
        return;
    }
    segments.push(Segment { kind: SegmentKind::Del, text: token.to_owned() });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(segments: &[Segment]) -> String {
        segments.iter().filter(|s| s.kind != SegmentKind::Del).map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn identical_text_is_a_single_equal_segment() {
        assert_eq!(compute_word_diff("hello", "hello"), vec![Segment { kind: SegmentKind::Equal, text: "hello".into() }]);
        assert_eq!(compute_word_diff("", ""), Vec::new());
    }

    #[test]
    fn a_word_swap_produces_del_and_ins() {
        let segments = compute_word_diff("I walk to school", "I run to school");
        assert_eq!(
            segments,
            vec![
                Segment { kind: SegmentKind::Equal, text: "I ".into() },
                Segment { kind: SegmentKind::Del, text: "walk".into() },
                Segment { kind: SegmentKind::Ins, text: "run".into() },
                Segment { kind: SegmentKind::Equal, text: " to school".into() },
            ]
        );
    }

    #[test]
    fn deleted_words_skip_whitespace_but_keep_spacing() {
        // The trailing whitespace of the deletion collapses, and the equal segment keeps its leading space.
        let segments = compute_word_diff("very very big", "very big");
        assert_eq!(rendered(&segments), "very big");
        assert!(segments.iter().any(|s| s.kind == SegmentKind::Del && s.text == "very"));
    }

    #[test]
    fn cjk_text_diffs_by_character() {
        let segments = compute_word_diff("今日は良い天気です", "今日はいい天気です");
        assert_eq!(rendered(&segments), "今日はいい天気です");
        assert!(segments.iter().any(|s| s.kind == SegmentKind::Del && s.text == "良"));
        assert!(segments.iter().any(|s| s.kind == SegmentKind::Ins && s.text == "い"));
    }

    #[test]
    fn apostrophes_and_hyphens_stay_in_the_word() {
        let segments = compute_word_diff("don't do it", "don't go it");
        assert!(segments.iter().any(|s| s.kind == SegmentKind::Del && s.text == "do"));
        assert!(segments.iter().any(|s| s.kind == SegmentKind::Ins && s.text == "go"));
    }

    #[test]
    fn reconstructing_the_target_always_works() {
        for (source, target) in [
            ("The cat sat on the mat.", "The cat is on the mat."),
            ("こんにちは世界", "こんばんは世界"),
            ("one two three", ""),
            ("", "one two three"),
            ("A very long sentence with many words inside", "A short sentence with words"),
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
        assert!(segments.iter().any(|s| s.kind == SegmentKind::Ins && s.text.ends_with('b')));
        assert_eq!(rendered(&segments), target);
    }
}
