use super::*;

#[test]
fn repairs_and_groups_language_examples() {
    let text = "Examples。```en First\n```ja 最初\n```\n```en\nSecond\n```";
    let nodes = parse_markdown(text, false);
    let MarkdownNode::Examples(first) = &nodes[1] else {
        panic!("{nodes:?}")
    };
    assert_eq!(
        first
            .iter()
            .map(|item| item.text.as_str())
            .collect::<Vec<_>>(),
        ["First", "最初"]
    );
    assert_eq!(first[1].language.unwrap().code, "ja");
    let MarkdownNode::Examples(second) = &nodes[2] else {
        panic!("{nodes:?}")
    };
    assert_eq!(second[0].text, "Second");
}

#[test]
fn understands_cjk_emphasis_and_safe_inline_content() {
    let nodes = parse_markdown(
        "前**（日本語）**後。<u>強調</u> ![alt](https://example.com/pixel) [link](file:///secret)",
        false,
    );
    let repr = format!("{nodes:?}");
    assert!(repr.contains("kind: Strong"), "{repr}");
    assert!(repr.contains("kind: Underline"), "{repr}");
    assert!(plain_text(&nodes).contains("alt"), "{repr}");
    assert!(!repr.contains("https://example.com"));
    assert!(repr.contains("Link(None)"), "{repr}");
    assert_eq!(without_open_fence("text\n> [!TI"), "text\n");
}

#[test]
fn recognizes_case_insensitive_alerts_and_preserves_code_fences() {
    let nodes = parse_markdown(
        "> [!tip]\n> Read this.\n\n````rust\nlet content = \"```\";\n````",
        false,
    );
    assert!(
        matches!(
            &nodes[0],
            MarkdownNode::Container {
                kind: Container::Quote(Some(AlertKind::Tip)),
                ..
            }
        ),
        "{nodes:?}"
    );
    let MarkdownNode::Examples(examples) = &nodes[1] else {
        panic!("{nodes:?}")
    };
    assert_eq!(examples[0].text, "let content = \"```\";");
}
