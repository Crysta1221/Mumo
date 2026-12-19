use super::*;

#[test]
fn title_uses_first_question_before_and_after_the_answer() {
    assert_eq!(
        quiz_chat_title(&[], None),
        ui_text!("messages.quiz.discussion")
    );
    assert_eq!(
        quiz_chat_title(&[], Some("\n  since と for の違いは？\n例文もください")),
        "since と for の違いは？"
    );
    let turns = [
        QuizExchange {
            question: "since と for の違いは？".into(),
            answer: "First answer".into(),
            title: None,
        },
        QuizExchange {
            question: "例文もください".into(),
            answer: "Second answer".into(),
            title: None,
        },
    ];
    assert_eq!(
        quiz_chat_title(&turns, Some("次の質問")),
        "since と for の違いは？"
    );
    assert_eq!(quiz_chat_title(&turns, None), "since と for の違いは？");
}

#[test]
fn title_shortens_long_questions_without_splitting_graphemes() {
    let emoji = "👩‍💻";
    let question = emoji.repeat(43);
    assert_eq!(
        quiz_chat_title(&[], Some(&question)),
        format!("{}…", emoji.repeat(42))
    );
}
