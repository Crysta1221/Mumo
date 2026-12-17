use std::sync::{Arc, Mutex};

use super::*;

fn collect(expect_lang: bool, pieces: &[&str]) -> (String, Option<String>, Vec<String>) {
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = seen.clone();
    let mut stream = TextStream::new(expect_lang, move |piece| {
        sink.lock().unwrap().push(piece.to_string())
    });
    for piece in pieces {
        stream.push(piece);
    }
    let (text, lang) = stream.finish();
    let shown = seen.lock().unwrap().clone();
    (text, lang, shown)
}

#[test]
fn think_filter_drops_reasoning_across_piece_boundaries() {
    let (text, _, shown) = collect(
        false,
        &["<th", "ink>plan", " it</thi", "nk>\n\nHello", " world"],
    );
    assert_eq!(text, "Hello world");
    assert_eq!(shown.concat(), "Hello world");
}

#[test]
fn language_line_is_taken_out_of_the_stream() {
    let (text, lang, shown) = collect(true, &["LA", "NG: Engl", "ish\nこんにちは", "、世界"]);
    assert_eq!(lang.as_deref(), Some("English"));
    assert_eq!(text, "こんにちは、世界");
    assert_eq!(shown.concat(), "こんにちは、世界");
}

#[test]
fn answer_without_the_language_line_is_shown_whole_and_at_once() {
    let (text, lang, shown) = collect(true, &["Hello", " there"]);
    assert_eq!(lang, None);
    assert_eq!(text, "Hello there");
    // The first piece already rules the marker out, so nothing waits for the end.
    assert_eq!(shown, vec!["Hello".to_string(), " there".to_string()]);
}

#[test]
fn unusable_discussion_titles_do_not_replace_the_answer() {
    assert_eq!(
        split_discussion_title("Plain Markdown"),
        ("Plain Markdown", None)
    );
    assert_eq!(
        split_discussion_title("TITLE: <tag>\nAnswer"),
        ("Answer", None)
    );
    let too_long = format!("TITLE: {}\nAnswer", "あ".repeat(43));
    assert_eq!(split_discussion_title(&too_long), ("Answer", None));
}
