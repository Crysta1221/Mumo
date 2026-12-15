use super::{day_label, new_session_label, session::chat_limit_for_message};
use crate::workspace::CHAT_PAGE_SIZE;
use jiff::civil::Date;
use mumo_core::storage::{ChatMessage, Mode};
use std::collections::BTreeMap;

fn user_msg(id: &str) -> ChatMessage {
    ChatMessage::User {
        id: id.into(),
        mode: Mode::Translate,
        text: format!("message {id}"),
        attachment: None,
        extra: BTreeMap::new(),
    }
}

#[test]
fn history_groups_by_calendar_day_across_month_boundaries() {
    let today = Date::new(2026, 1, 1).unwrap();
    assert_eq!(day_label(today, today), "今日");
    assert_eq!(day_label(today, Date::new(2025, 12, 31).unwrap()), "昨日");
    assert_eq!(
        day_label(today, Date::new(2025, 12, 30).unwrap()),
        "2025年12月30日"
    );
}

#[test]
fn new_session_label_matches_active_mode() {
    assert_eq!(new_session_label(Mode::Translate), "新しく翻訳");
    assert_eq!(new_session_label(Mode::Talk), "新しく会話");
    assert_eq!(new_session_label(Mode::Learn), "新しく学習");
}

#[test]
fn chat_limit_expands_for_early_message_in_long_history() {
    let messages: Vec<ChatMessage> = (0..100).map(|i| user_msg(&format!("m-{i}"))).collect();
    // Early message (index 5) requires at least 95 messages to be visible.
    assert_eq!(
        chat_limit_for_message(&messages, "m-5", CHAT_PAGE_SIZE),
        Some(95)
    );
    // Recent message (index 95) keeps the existing page size.
    assert_eq!(
        chat_limit_for_message(&messages, "m-95", CHAT_PAGE_SIZE),
        Some(CHAT_PAGE_SIZE)
    );
    // Same-session jump with an already expanded limit preserves it.
    assert_eq!(chat_limit_for_message(&messages, "m-80", 60), Some(60));
    // Missing message returns None.
    assert_eq!(
        chat_limit_for_message(&messages, "missing", CHAT_PAGE_SIZE),
        None
    );
}
