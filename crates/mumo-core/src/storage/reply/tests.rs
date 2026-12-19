use super::*;
use crate::quiz::{QuizResponse, QuizVerdict};

#[test]
fn discussion_roundtrips_without_entering_drill_history() {
    let mut reply = Reply::from_value(json!({
        "type":"quiz", "kind":"fill", "prompt":"Hello", "answers":["hi"],
        "explain":"Greeting", "future":true
    }));
    let before = reply.quiz().unwrap().decoded().unwrap().history_text();
    assert!(reply.quiz().unwrap().discussion().is_empty());
    let turns = vec![
        QuizExchange {
            question: "Why?".into(),
            answer: "Informal.".into(),
            title: Some("Greeting register".into()),
        },
        QuizExchange {
            question: "Example?".into(),
            answer: "Hi there!".into(),
            title: None,
        },
    ];
    reply
        .apply_quiz_edit(&QuizEdit::Discussion(turns.clone()))
        .unwrap();
    let wire = serde_json::to_value(reply).unwrap();
    assert_eq!(wire["future"], true);
    assert_eq!(wire["discussion"][0]["title"], "Greeting register");
    assert!(wire["discussion"][1].get("title").is_none());
    let restored = Reply::from_value(wire);
    let quiz = restored.quiz().unwrap();
    assert_eq!(quiz.discussion(), turns);
    assert_eq!(quiz.decoded().unwrap().history_text(), before);
}

#[test]
fn known_partial_and_future_replies_roundtrip_exactly() {
    let fixtures = [
        (
            ReplyKind::Translation,
            json!({"type":"translation","text":"Hi","notes":[{"term":"a","text":"b","future":null}],"target":"en","translationOnly":true,"future":{"array":[1,null]}}),
        ),
        (
            ReplyKind::Correction,
            json!({"type":"correction","sourceText":"I are","cards":[{"cleanText":"I am","future":42}],"feedback":null}),
        ),
        (
            ReplyKind::Answer,
            json!({"type":"answer","markdown":"**Hello**","optional":null}),
        ),
        (
            ReplyKind::Quiz,
            json!({"type":"quiz","kind":"fill","prompt":"Hello","answers":["hi"],"explain":"Explanation","other":true}),
        ),
        (
            ReplyKind::Quiz,
            json!({"type":"quiz","kind":"future","prompt":"Partial","missing":true}),
        ),
        (
            ReplyKind::Document,
            json!({"type":"document","target":"en","pages":[{"future":"preserved","blocks":[]}]}),
        ),
        (
            ReplyKind::Error,
            json!({"type":"error","message":"Offline","code":null}),
        ),
        (
            ReplyKind::Other,
            json!({"type":"future","text":"Readable","data":{"opaque":[1,2]}}),
        ),
        (ReplyKind::Other, json!({"kind":"answer","text":"Legacy"})),
    ];
    for (kind, wire) in fixtures {
        let reply: Reply = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(reply.kind(), kind);
        if let Some(quiz) = reply.quiz() {
            let _ = quiz.decoded(); // Materializing typed data cannot affect serialization.
        }
        assert_eq!(serde_json::to_value(&reply).unwrap(), wire);
        assert_eq!(reply.clone(), reply);
    }
}

#[test]
fn quiz_edits_refresh_the_cache_and_preserve_an_existing_attempt() {
    let mut reply = Reply::from_value(json!({
        "type":"quiz","kind":"fill","prompt":"Hello","answers":["hi"],
        "explain":"Explanation","future":null
    }));
    let attempt = QuizAttempt {
        response: QuizResponse::Text("hi".into()),
        verdict: QuizVerdict::Correct,
    };
    let decoded = reply.quiz().unwrap().decoded().unwrap();
    assert!(std::ptr::eq(
        decoded,
        reply.quiz().unwrap().decoded().unwrap()
    ));
    assert!(decoded.attempt.is_none());
    assert!(
        reply
            .apply_quiz_edit(&QuizEdit::Attempt(attempt.clone()))
            .is_some()
    );
    assert_eq!(
        reply.quiz().unwrap().decoded().unwrap().attempt.as_ref(),
        Some(&attempt)
    );
    let preferred = QuizAttempt {
        response: QuizResponse::Text("no".into()),
        verdict: QuizVerdict::Wrong,
    };
    assert!(
        reply
            .apply_quiz_edit(&QuizEdit::Attempt(preferred))
            .is_some()
    );
    assert_eq!(
        reply.quiz().unwrap().decoded().unwrap().attempt.as_ref(),
        Some(&attempt)
    );
    assert!(reply.apply_quiz_edit(&QuizEdit::ShowHint).is_some());
    assert!(reply.quiz().unwrap().decoded().unwrap().hint_shown);
    assert_eq!(reply.as_value()["future"], Value::Null);
    assert!(reply.as_value().get("future").is_some());
}

#[test]
fn editing_document_preserves_unknown_page_and_block_fields() {
    let mut reply = Reply::from_value(json!({
        "type":"document", "target":"en", "pages":[{
            "futurePage":7, "blocks":[{
                "source":"source","translation":"old","x":0,"y":1,"width":2,"height":3,"size":9,"futureBlock":true
            }]
        }]
    }));
    let mut typed = reply.document().unwrap().decode_for_editor().unwrap();
    typed.pages[0].blocks[0].translation = "edited".into();
    assert!(reply.update_document_pages(&StoredDocumentPages::encode(&typed.pages).unwrap()));
    assert_eq!(reply.as_value()["pages"][0]["futurePage"], 7);
    assert_eq!(
        reply.as_value()["pages"][0]["blocks"][0]["futureBlock"],
        true
    );
    let kept = reply.document().unwrap().decode_for_editor().unwrap();
    assert_eq!(kept.pages[0].blocks[0].translation, "edited");
}
#[test]
fn graded_fill_saves_feedback_together_once() {
    use crate::quiz::{FillGrade, QuizAttempt, QuizResponse, QuizVerdict};
    let mut reply = Reply::from_value(
        json!({"type":"quiz","kind":"fill","prompt":"Postpone","targetLanguage":"English"}),
    );
    assert!(reply.quiz().unwrap().decoded().unwrap().question.is_valid());
    let edit = QuizEdit::Graded(FillGrade {
        attempt: QuizAttempt {
            response: QuizResponse::Text("push back".into()),
            verdict: QuizVerdict::Correct,
        },
        example: "push back".into(),
        explanation: "Natural.".into(),
    });
    assert!(reply.apply_quiz_edit(&edit).is_some());
    assert!(reply.apply_quiz_edit(&edit).is_none());
    let quiz = reply.quiz().unwrap().decoded().unwrap();
    assert_eq!(quiz.attempt.as_ref().unwrap().verdict, QuizVerdict::Correct);
    assert_eq!(quiz.question.answer_text(), Some("push back"));
    assert_eq!(quiz.explain, "Natural.");
    assert_eq!(quiz.extra["targetLanguage"], "English");
}
