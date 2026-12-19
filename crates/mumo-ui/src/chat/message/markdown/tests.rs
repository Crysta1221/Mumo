use super::*;
use mumo_core::theme::space_palette;

#[test]
fn example_playback_is_independent_for_each_language_card_and_message() {
    let nodes = parse_markdown(
        "```en\nPlease refer to the attached document.\n```\n```ja\nTranslation\n```",
        false,
    );
    let MarkdownNode::Examples(rows) = &nodes[0] else {
        panic!()
    };
    assert_eq!(rows[0].language.unwrap().code, "en");
    assert_eq!(rows[1].language.unwrap().code, "ja");
    let cards = Examples {
        message: None,
        next: std::cell::Cell::new(0),
        next_inline: std::cell::Cell::new(0),
        selection_order: 0,
        scope: "test".into(),
    };
    let slot = example_slot("a", cards.next_card(), 0);
    assert_ne!(slot, example_slot("a", 0, 1));
    assert_ne!(slot, example_slot("a", cards.next_card(), 0));
    assert_ne!(slot, example_slot("b", 0, 0));
}

#[test]
fn inline_code_keeps_byte_ranges_and_nested_links() {
    let nodes = parse_markdown("前`refer to`後、[`consult`](https://example.com)。", false);
    let mut inline = Inline::default();
    inline.append(
        &nodes,
        &space_palette(ColorScheme::Dark),
        HighlightStyle::default(),
        false,
        None,
    );
    assert_eq!(inline.text, "前refer to後、consult。");
    assert_eq!(
        inline
            .code
            .iter()
            .map(|range| &inline.text[range.clone()])
            .collect::<Vec<_>>(),
        ["refer to", "consult"],
    );
    assert_eq!(
        inline.links,
        [(inline.code[1].clone(), "https://example.com".into())]
    );
}

#[test]
fn selection_orders_inline_and_fenced_runs_before_the_next_message() {
    let first = super::super::transcript_order(0);
    let next = super::super::transcript_order(1);
    let cards = Examples {
        message: None,
        scope: "test".into(),
        next: std::cell::Cell::new(0),
        next_inline: std::cell::Cell::new(0),
        selection_order: first,
    };
    let inline = cards.order(cards.next_inline());
    let fenced = cards.order(cards.next_inline());
    let following = cards.order(cards.next_inline());
    assert!(inline < fenced && fenced < following && following < next);
}
