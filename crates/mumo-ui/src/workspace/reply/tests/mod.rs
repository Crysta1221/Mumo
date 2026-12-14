use super::*;
use mumo_core::{paths::AppPaths, storage::SessionFile};
use uuid::Uuid;

fn document(text: &str) -> DocumentReply {
    serde_json::from_value(json!({
        "type": "document", "target": "en",
        "pages": [{"blocks": [{
            "source": "test", "translation": text,
            "x": 0, "y": 0, "width": 10, "height": 10, "size": 9
        }]}]
    }))
    .unwrap()
}

#[test]
fn document_saves_coalesce_edits_and_allow_retry() {
    let loc = ReplyLocation {
        session_id: "chat".into(),
        message_id: "reply".into(),
    };
    let mut saves = HashMap::new();
    let first = DocumentSave::queue(&mut saves, &loc, document("first")).unwrap();
    assert!(DocumentSave::queue(&mut saves, &loc, document("second")).is_none());
    assert!(DocumentSave::queue(&mut saves, &loc, document("last")).is_none());
    let save = saves.get_mut(&loc).unwrap();
    let last = save.newer_than(&first).unwrap();
    assert_eq!(last.pages[0].blocks[0].translation, "last");
    assert!(save.newer_than(&last).is_none());

    save.state = HistorySave::Failed("disk full".into());
    let retry = DocumentSave::queue(&mut saves, &loc, (*last).clone()).unwrap();
    assert_eq!(retry.pages[0].blocks[0].translation, "last");
    assert!(saves[&loc].newer_than(&retry).is_none());
}

#[tokio::test]
async fn document_save_reports_missing_reply_and_preserves_metadata_on_retry() {
    let loc = ReplyLocation {
        session_id: Uuid::new_v4().to_string(),
        message_id: Uuid::new_v4().to_string(),
    };
    let dir = std::env::temp_dir().join(format!("mumo-history-test-{}", loc.session_id));
    let paths = AppPaths::new(dir.join("config"), dir.join("data"));
    let store = SessionStore::new(&paths);
    let runtime = tokio::runtime::Handle::current();
    let edit = document("saved");
    assert!(
        save_document_pages(&runtime, store.clone(), &loc, 2, &edit)
            .await
            .is_err()
    );
    assert!(!dir.exists());

    let path = paths
        .sessions_dir()
        .join(format!("{}.json", loc.session_id));
    std::fs::create_dir_all(paths.sessions_dir()).unwrap();
    std::fs::write(&path, "{broken").unwrap();
    assert!(
        save_document_pages(&runtime, store.clone(), &loc, 2, &edit)
            .await
            .is_err()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{broken");

    let session: SessionFile = serde_json::from_value(json!({
        "id": loc.session_id, "title": "test", "createdAt": 1,
        "messages": [{
            "role": "assistant", "mode": "translate", "id": loc.message_id,
            "reply": {"type": "document", "pages": [], "target": "en", "extra": 42}
        }]
    }))
    .unwrap();
    store.save(&session).unwrap();
    let pages = save_document_pages(&runtime, store.clone(), &loc, 3, &edit)
        .await
        .unwrap();
    let file = store.load(&loc.session_id).unwrap();
    let ChatMessage::Assistant {
        reply: Some(reply), ..
    } = &file.messages[0]
    else {
        panic!("missing reply");
    };
    assert_eq!(reply["pages"], pages);
    assert_eq!(reply["pages"][0]["blocks"][0]["translation"], "saved");
    assert_eq!(reply["extra"], 42);
    assert_eq!(file.updated_at, Some(3));
    std::fs::remove_dir_all(dir).unwrap();
}
