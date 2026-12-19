use serde_json::json;

use super::*;

#[test]
fn strips_letter_labels_from_choices() {
    assert_eq!(strip_choice_label("(A) thorough"), "thorough");
    assert_eq!(strip_choice_label("B. thoroughly"), "thoroughly");
    assert_eq!(strip_choice_label("C) efficient"), "efficient");
    assert_eq!(strip_choice_label("A fast reply"), "A fast reply");
    assert_eq!(strip_choice_label("  plain  "), "plain");
}

#[test]
fn choice_needs_an_answer_inside_the_list() {
    let ok = json!({"kind":"choice","prompt":"He works ____.","choices":["(A) hard","B. hardly"],"answer":0,"explain":"副詞です。"});
    match parse_quiz(&ok, "English").unwrap() {
        HarnessReplyOutput::Quiz {
            choices, answer, ..
        } => {
            assert_eq!(choices, ["hard", "hardly"]);
            assert_eq!(answer, Some(0));
        }
        _ => panic!("expected a quiz"),
    }
    let out_of_range =
        json!({"kind":"choice","prompt":"p","choices":["a","b"],"answer":2,"explain":"e"});
    assert!(parse_quiz(&out_of_range, "English").is_err());
}

#[test]
fn open_fill_ignores_suggested_answers_and_word_counts() {
    let reply=parse_quiz(&json!({"kind":"fill","prompt":"延期する（2語）","hint":"日程の変更","answers":["put off"],"explain":"put off"}),"English").unwrap();
    assert_eq!(
        serde_json::to_value(reply).unwrap(),
        json!({"type":"quiz","kind":"fill","prompt":"延期する","hint":"日程の変更","targetLanguage":"English"})
    );
    assert!(
        parse_quiz(
            &json!({"kind":"fill","prompt":"2語で答えてください"}),
            "English"
        )
        .is_err()
    );
    assert!(parse_quiz(&json!({"kind":"fill","prompt":"延期する"}), "English").is_ok());
    assert!(matches!(
        parse_quiz(
            &json!({"kind":"reply","markdown":"よくできました。"}),
            "English"
        )
        .unwrap(),
        HarnessReplyOutput::Answer { .. }
    ));
}
