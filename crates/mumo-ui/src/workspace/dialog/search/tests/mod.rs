use super::*;
use mumo_core::storage::Mode;
use serde_json::json;
use std::collections::BTreeMap;

fn indexed(id: &str, text: &str) -> IndexedMessageText {
    IndexedMessageText {
        message_id: id.into(),
        text: text.into(),
    }
}

#[test]
fn edits_invalidate_pending_batches_even_when_the_query_is_retyped() {
    let mut state = SearchState {
        query: "test".into(),
        failed_count: 2,
        ..Default::default()
    };
    state.matches.insert(
        "a".into(),
        BodyMatch {
            message_id: "m1".into(),
            excerpt: "test".into(),
        },
    );
    state.reset_results();
    assert!(state.matches.is_empty());
    assert_eq!(state.failed_count, 0);
    assert_ne!(state.query, "test");
}

#[test]
fn repeated_queries_reuse_text_and_oversized_entries_still_match() {
    let mut cache = BodyCache::default();
    let hit = cache
        .search::<&str>("1", "猫", "猫", || Ok(vec![indexed("m1", "犬と猫")]))
        .unwrap();
    assert_eq!(
        hit,
        Some(BodyMatch {
            message_id: "m1".into(),
            excerpt: "犬と猫".into(),
        })
    );
    assert!(
        cache
            .search::<&str>("1", "鳥", "鳥", || panic!("reloaded"))
            .unwrap()
            .is_none()
    );
    let hit = cache
        .search::<&str>("2", "a", "a", || {
            Ok(vec![indexed("m2", &"a".repeat(BODY_CACHE_BYTES))])
        })
        .unwrap();
    assert_eq!(
        hit,
        Some(BodyMatch {
            message_id: "m2".into(),
            excerpt: format!("{}…", "a".repeat(61)),
        })
    );
    assert!(!cache.lines.contains_key("2"));
}

#[test]
fn body_search_returns_error_on_load_failure_and_distinguishes_from_zero_results() {
    let mut cache = BodyCache::default();
    let err = cache.search::<&str>("bad", "hello", "hello", || Err("io failure"));
    assert_eq!(err, Err("io failure"));
    assert!(!cache.lines.contains_key("bad"));

    assert_eq!(
        search_empty_state(false, 1, "hello"),
        SearchEmptyState::ReadFailed
    );
    assert_eq!(
        search_empty_state(false, 0, "hello"),
        SearchEmptyState::NoResults
    );
    assert_eq!(
        search_empty_state(true, 0, "hello"),
        SearchEmptyState::HistoryEmpty
    );
    assert_eq!(
        search_empty_state(false, 2, "   "),
        SearchEmptyState::NoResults
    );
}

#[test]
fn body_search_resolves_target_message_id_in_long_session() {
    let file = SessionFile {
        id: "s1".into(),
        title: "Long session".into(),
        created_at: 0,
        updated_at: None,
        messages: vec![
            ChatMessage::User {
                id: "u1".into(),
                mode: Mode::Translate,
                text: "early needle phrase".into(),
                attachment: None,
                extra: BTreeMap::new(),
            },
            ChatMessage::Assistant {
                id: "a1".into(),
                mode: Mode::Translate,
                model_ref: None,
                reply: Some(json!({"type": "translation", "text": "後の訳文"})),
                extra: BTreeMap::new(),
            },
        ],
        extra: BTreeMap::new(),
    };
    let texts = extract_session_texts(&file);
    let early = find_match(&texts, "needle", "needle").unwrap();
    assert_eq!(early.message_id, "u1");
    let reply = find_match(&texts, "訳文", "訳文").unwrap();
    assert_eq!(reply.message_id, "a1");
}

#[test]
fn excerpts_keep_unicode_context_on_both_sides() {
    let text = format!("{}猫{}", "鳥".repeat(17), "🐈".repeat(61));
    assert_eq!(
        slice_context(&text, 51, 54),
        format!("…{}猫{}…", "鳥".repeat(16), "🐈".repeat(60))
    );
    assert_eq!(slice_context("猫🐈", 0, 2), "猫🐈");
}
