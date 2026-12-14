use super::*;

const FIRST: &str = "2678f02e-a6de-4eca-b43e-660ea5f8ad07";
const SECOND: &str = "2678f02e-a6de-4eca-b43e-660ea5f8ad08";
const MESSAGE: &str = "9678f02e-a6de-4eca-b43e-660ea5f8ad07";

#[test]
fn appending_a_turn_and_editing_a_reply_preserve_both_changes() {
    for append_first in [true, false] {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(directory.path(), directory.path());
        let store = SessionStore::new(&paths);
        let session: SessionFile = serde_json::from_value(json!({
            "id": FIRST, "title": "Practice", "createdAt": 1, "unknown": "keep",
            "messages": [{"id": "quiz", "role": "assistant", "mode": "learn", "reply": {
                "type": "quiz", "hint": "Think again", "futureField": 123
            }}]
        }))
        .unwrap();
        store.save(&session).unwrap();
        store.rename(FIRST, "Renamed").unwrap();
        let turn: [ChatMessage; 2] = serde_json::from_value(json!([
                {"id": "question", "role": "user", "mode": "talk", "text": "Hello"},
                {"id": "answer", "role": "assistant", "mode": "talk", "reply": {"type": "answer", "markdown": "Hi"}}
            ])).unwrap();
        let append = || store.append_turn(FIRST, None, turn.clone(), 3).unwrap();
        let answer_quiz = || {
            assert_eq!(
                store
                    .edit_reply(FIRST, "quiz", 2, |reply| {
                        reply["attempt"] = json!({"response": 0});
                    })
                    .unwrap(),
                Some(())
            );
        };
        if append_first {
            append();
            answer_quiz();
        } else {
            answer_quiz();
            append();
        }
        append(); // An append retried after a partial save must not duplicate the turn.
        store
            .edit_reply(FIRST, "quiz", 4, |reply| reply["hintShown"] = json!(true))
            .unwrap();

        let loaded = store.load(FIRST).unwrap();
        assert_eq!(&loaded.messages[1..], &turn);
        assert_eq!(loaded.title, "Renamed");
        assert_eq!(loaded.extra["unknown"], "keep");
        let ChatMessage::Assistant {
            reply: Some(reply), ..
        } = &loaded.messages[0]
        else {
            panic!()
        };
        assert_eq!(reply["attempt"]["response"], 0);
        assert_eq!(reply["hintShown"], true);
        assert_eq!(reply["futureField"], 123);
        let index = store.load_index().unwrap();
        assert_eq!(index.entries[0].mode, Mode::Talk);
        assert_eq!(index.entries[0].updated_at, 4);
    }
}

#[test]
fn retry_replaces_the_original_answer_without_appending_a_turn() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let store = SessionStore::new(&paths);
    let session: SessionFile = serde_json::from_value(json!({
        "id": FIRST, "title": "Practice", "createdAt": 1,
        "messages": [
            {"role": "user", "id": "question", "mode": "translate", "text": "Hello"},
            {"role": "assistant", "id": "answer", "mode": "translate", "reply": {"type": "error"}},
            {"role": "user", "id": "next", "mode": "talk", "text": "What does it mean?"}
        ]
    }))
    .unwrap();
    store.save(&session).unwrap();
    store.rename(FIRST, "Renamed").unwrap();
    let replacement = serde_json::from_value::<ChatMessage>(json!({
        "role": "assistant", "id": "answer", "mode": "translate",
        "modelRef": "provider/model", "reply": {
            "type": "translation", "text": "こんにちは", "notes": [],
            "source": "英語", "target": "日本語", "style": ""
        }
    }))
    .unwrap();

    store
        .replace_assistant(FIRST, replacement.clone(), 4)
        .unwrap();
    let loaded = store.load(FIRST).unwrap();
    assert_eq!(loaded.title, "Renamed");
    assert_eq!(
        loaded.messages,
        [
            session.messages[0].clone(),
            replacement,
            session.messages[2].clone()
        ]
    );
    assert_eq!(loaded.updated_at, Some(4));
}

#[test]
fn edits_the_original_session_and_does_not_recreate_deleted_history() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let store = SessionStore::new(&paths);
    for (id, reply) in [
        (
            FIRST,
            json!({"type": "translation", "text": "翻訳", "notes": [], "providerId": "routed", "modelId": "actual"}),
        ),
        (
            SECOND,
            json!({"type": "translation", "text": "翻訳", "notes": [], "modelRef": "legacy:actual"}),
        ),
    ] {
        let session: SessionFile = serde_json::from_value(json!({
            "id": id, "title": "Translation", "createdAt": 1,
            "messages": [{"id": MESSAGE, "role": "assistant", "mode": "translate",
                "modelRef": "initial:other", "reply": reply}]
        }))
        .unwrap();
        store.save(&session).unwrap();
    }
    store.load(SECOND).unwrap();
    assert_eq!(
        store
            .edit_reply(FIRST, MESSAGE, 2, |reply| {
                reply["back"] = json!("Back translation");
            })
            .unwrap(),
        Some(())
    );
    for (id, expected_ref, expected_back) in [
        (FIRST, "routed:actual", json!("Back translation")),
        (SECOND, "legacy:actual", Value::Null),
    ] {
        let file = store.load(id).unwrap();
        let ChatMessage::Assistant {
            model_ref,
            reply: Some(reply),
            ..
        } = &file.messages[0]
        else {
            panic!()
        };
        assert_eq!(model_ref.as_deref(), Some(expected_ref));
        assert_eq!(reply["back"], expected_back);
    }
    store.delete(FIRST).unwrap();
    assert_eq!(
        store
            .edit_reply(FIRST, MESSAGE, 3, |_| panic!(
                "Deleted reply must not be edited"
            ))
            .unwrap(),
        None::<()>
    );
    assert!(!store.path(FIRST).unwrap().exists());
}

#[test]
fn loads_and_normalizes_pdf_locations_from_early_gpui_history() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let store = SessionStore::new(&paths);
    let bytes = b"%PDF-1.4 fixture";
    let location = PdfLocation {
        session_id: FIRST.into(),
        message_id: MESSAGE.into(),
    };
    store.pdfs().save(&location, bytes).unwrap();
    atomic::write_json(
        &store.path(FIRST).unwrap(),
        &json!({
            "id": FIRST, "title": "PDF", "createdAt": 17,
            "messages": [{
                "id": MESSAGE, "role": "user", "mode": "translate", "text": "",
                "attachment": {
                    "name": "source.pdf", "mimeType": "application/pdf",
                    "size": bytes.len(), "pdfRef": location
                }
            }]
        }),
    )
    .unwrap();

    let session = store.load(FIRST).unwrap();
    let ChatMessage::User {
        attachment: Some(attachment),
        ..
    } = &session.messages[0]
    else {
        panic!("Expected a PDF attachment");
    };
    assert_eq!(attachment["storage"], json!(location));
    assert!(attachment.get("pdfRef").is_none());
    assert_eq!(store.pdfs().load(&location).unwrap(), bytes);
    store.save(&session).unwrap();
    let stored: Value = atomic::read_json(&store.path(FIRST).unwrap()).unwrap();
    assert_eq!(stored["messages"][0]["attachment"], *attachment);
}

#[test]
fn repairs_index_and_migrates_legacy_replies_and_attachments() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let store = SessionStore::new(&paths);
    let bytes = b"%PDF-1.4 fixture";
    atomic::write_json(&store.path(FIRST).unwrap(), &json!({
            "id": FIRST, "title": "old", "createdAt": 17, "unknown": "keep",
            "messages": [
                {"id": MESSAGE, "role": "user", "mode": "talk", "text": "pdf", "attachment": {
                    "name": "source.pdf", "mimeType": "application/pdf", "data": STANDARD.encode(bytes)
                }},
                {"id": "image", "role": "user", "mode": "learn", "text": "image", "image": {
                    "name": "source.png", "mimeType": "image/png", "data": "AQI="
                }},
                {"id": "correction", "role": "assistant", "mode": "learn", "reply": {
                    "kind": "correction", "before": "I ", "removed": "are", "added": "am", "after": ".", "note": "Agreement"
                }},
                {"id": "pending", "role": "assistant", "mode": "talk", "reply": null}
            ]
        })).unwrap();
    atomic::write_json(&store.index_path(), &json!({
            "sessions": [{"id": SECOND, "title": "missing", "mode": "talk", "createdAt": 1, "updatedAt": 1}, "broken"],
            "__configurate_version__": 1
        })).unwrap();

    let index = store.load_index().unwrap();
    assert!(index.repaired);
    assert_eq!(index.entries.len(), 1);
    assert_eq!(index.entries[0].mode, Mode::Learn);
    assert_eq!(index.entries[0].updated_at, 17);
    assert_eq!(index.extra["__configurate_version__"], 1);
    assert!(!store.load_index().unwrap().repaired);
    let searchable = store.load_for_search(FIRST).unwrap();
    let session = store.load(FIRST).unwrap();
    assert_eq!(searchable.messages, session.messages);
    assert_eq!(session.messages.len(), 3);
    assert_eq!(session.extra["unknown"], "keep");
    let ChatMessage::User {
        attachment: Some(attachment),
        ..
    } = &session.messages[0]
    else {
        panic!()
    };
    let location = serde_json::from_value(attachment["storage"].clone()).unwrap();
    assert_eq!(store.pdfs().load(&location).unwrap(), bytes);
    assert!(attachment.get("data").is_none());
    let ChatMessage::User {
        attachment: Some(attachment),
        ..
    } = &session.messages[1]
    else {
        panic!()
    };
    assert_eq!(attachment["mimeType"], "image/png");
    let ChatMessage::Assistant {
        reply: Some(reply), ..
    } = &session.messages[2]
    else {
        panic!()
    };
    assert_eq!(reply["sourceText"], "I are.");
    assert_eq!(reply["cards"][0]["cleanText"], "I am.");
    store.rename(FIRST, "renamed").unwrap();
    assert_eq!(store.load(FIRST).unwrap().title, "renamed");
    store.delete(FIRST).unwrap();
    assert!(store.load_index().unwrap().entries.is_empty());
    assert!(store.pdfs().load(&location).is_err());
}
