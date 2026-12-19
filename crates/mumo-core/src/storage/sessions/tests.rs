use super::*;
use crate::{
    harness::types::VerifyBackOutput,
    quiz::{QuizAttempt, QuizResponse, QuizVerdict},
    storage::reply::QuizEdit,
};

const FIRST: &str = "2678f02e-a6de-4eca-b43e-660ea5f8ad07";
const SECOND: &str = "2678f02e-a6de-4eca-b43e-660ea5f8ad08";
const MESSAGE: &str = "9678f02e-a6de-4eca-b43e-660ea5f8ad07";

#[test]
fn a_saved_turn_returns_one_reconciled_index_and_invalidates_stale_snapshots() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let store = SessionStore::new(&paths);
    let other = SessionStore::new(&paths);
    let new_session: SessionFile = serde_json::from_value(json!({
        "id": FIRST, "title": "Before", "createdAt": 1, "messages": []
    }))
    .unwrap();
    let messages: [ChatMessage; 2] = serde_json::from_value(json!([
        {"role": "user", "id": "q", "mode": "talk", "text": "Question"},
        {"role": "assistant", "id": "a", "mode": "talk", "reply": {"type": "answer", "markdown": "Answer"}}
    ])).unwrap();
    let created = store
        .append_turn(FIRST, Some(new_session), messages.clone(), 2)
        .unwrap();
    assert!(other.is_current_index(&created));
    assert_eq!(created.entries[0].updated_at, 2);
    assert!(other.rename(FIRST, "After").unwrap());
    assert!(!store.is_current_index(&created));

    // Recover an unindexed conversation and keep metadata unknown to this version.
    atomic::write_json(
        &store.path(SECOND).unwrap(),
        &json!({
            "id": SECOND, "title": "Other", "createdAt": 3,
            "messages": [{"role": "user", "id": "q", "mode": "learn", "text": "Example"}]
        }),
    )
    .unwrap();
    let mut on_disk: Value = atomic::read_json(&store.index_path()).unwrap();
    on_disk["future"] = json!(true);
    on_disk["sessions"][0]["extraField"] = json!(42);
    atomic::write_json(&store.index_path(), &on_disk).unwrap();

    let reads = || store.state.index_reads.load(Ordering::Relaxed);
    let scans = || store.state.directory_scans.load(Ordering::Relaxed);
    let before = (reads(), scans());
    let saved = store.append_turn(FIRST, None, messages.clone(), 5).unwrap();
    assert_eq!((reads(), scans()), (before.0 + 1, before.1 + 1));
    assert!(other.is_current_index(&saved));
    assert_eq!(saved.entries.len(), 2);
    assert_eq!(saved.entries[0].title, "After");
    assert_eq!(saved.entries[0].extra["extraField"], 42);
    assert_eq!(saved.entries[1].id, SECOND);
    assert_eq!(saved.extra["future"], true);
    let written: Value = atomic::read_json(&store.index_path()).unwrap();
    assert_eq!(written, serde_json::to_value(&saved).unwrap());
    assert!(written.get("revision").is_none());

    let replacement = other
        .replace_assistant(FIRST, messages[1].clone(), 6)
        .unwrap();
    assert_eq!((reads(), scans()), (before.0 + 2, before.1 + 2));
    assert!(!store.is_current_index(&saved));
    assert!(store.is_current_index(&replacement));
    assert_eq!(replacement.entries[0].updated_at, 6);
    store.delete(SECOND).unwrap();
    assert!(!other.is_current_index(&replacement));
    assert_eq!(store.load_index().unwrap().entries.len(), 1);
}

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
                        reply.apply_quiz_edit(&QuizEdit::Attempt(QuizAttempt {
                            response: QuizResponse::Choice(0),
                            verdict: QuizVerdict::Correct,
                        }));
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
            .edit_reply(FIRST, "quiz", 4, |reply| {
                reply.apply_quiz_edit(&QuizEdit::ShowHint);
            })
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
        assert_eq!(reply.as_value()["attempt"]["response"], 0);
        assert_eq!(reply.as_value()["hintShown"], true);
        assert_eq!(reply.as_value()["futureField"], 123);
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
                reply.apply_back_translation(&Ok(VerifyBackOutput {
                    back: "Back translation".into(),
                    check: None,
                }));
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
        assert_eq!(reply.as_value()["back"], expected_back);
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
    assert_eq!(reply.as_value()["sourceText"], "I are.");
    assert_eq!(reply.as_value()["cards"][0]["cleanText"], "I am.");
    store.rename(FIRST, "renamed").unwrap();
    assert_eq!(store.load(FIRST).unwrap().title, "renamed");
    store.delete(FIRST).unwrap();
    assert!(store.load_index().unwrap().entries.is_empty());
    assert!(store.pdfs().load(&location).is_err());
}

#[test]
fn failed_index_replace_recovers_latest_metadata_after_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let store = SessionStore::new(&paths);
    let mut file: SessionFile = serde_json::from_value(json!({
        "id": FIRST, "title": "Before", "createdAt": 1,
        "messages": [{"role":"user","id":"q","mode":"talk","text":"Hello"}]
    }))
    .unwrap();
    store.save(&file).unwrap();
    let stale = fs::read(store.index_path()).unwrap();
    let index = store.load_index().unwrap();
    fs::remove_file(store.index_path()).unwrap();
    fs::create_dir(store.index_path()).unwrap();
    file.title = "After".into();
    file.updated_at = Some(9);
    assert!(store.save_locked(file, index).is_err());
    fs::remove_dir(store.index_path()).unwrap();
    fs::write(store.index_path(), stale).unwrap();
    drop(store);
    let store = SessionStore::new(&paths);
    assert_eq!(store.load(FIRST).unwrap().title, "After");
    let repaired = store.load_index().unwrap();
    assert!(repaired.repaired);
    assert_eq!(repaired.entries[0].updated_at, 9);
    assert_eq!(repaired.entries[0].title, "After");
    assert!(!store.load_index().unwrap().repaired);
}

#[test]
fn reloads_text_document_without_an_external_file() {
    let directory = tempfile::tempdir().unwrap();
    let store = SessionStore::new(&AppPaths::new(directory.path(), directory.path()));
    let source = "日本語\n".repeat(81);
    let file = json!({"name":"sample.md","mimeType":"text/plain","large":true,"size":source.len()});
    atomic::write_json(&store.path(FIRST).unwrap(),&json!({
      "id":FIRST,"title":"sample.md","createdAt":17,
      "messages":[{"id":MESSAGE,"role":"user","mode":"translate","text":source,"attachment":file}]
    })).unwrap();
    let session = store.load(FIRST).unwrap();
    let ChatMessage::User {
        attachment: Some(metadata),
        text,
        ..
    } = &session.messages[0]
    else {
        panic!("missing text document")
    };
    assert_eq!(metadata, &file);
    assert_eq!(text, &source);
}
