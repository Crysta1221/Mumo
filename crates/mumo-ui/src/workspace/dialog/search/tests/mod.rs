use super::*;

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
fn search_distinguishes_read_failure_from_empty_results() {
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
