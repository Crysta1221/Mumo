use super::*;

#[test]
fn copies_the_original_translation_without_soft_breaks_or_preview_dots() {
    let mut patch = Patch::status("Open the settings to continue", 90);
    patch.rendered = "Open the\nsettings…".into();
    let selection = Selection::Range {
        anchor: TextPosition {
            patch: 0,
            offset: patch.rendered.len(),
        },
        head: TextPosition {
            patch: 0,
            offset: 5,
        },
    };
    assert_eq!(
        selection.text(std::slice::from_ref(&patch)).as_deref(),
        Some("the settings")
    );
    assert_eq!(
        Selection::All.text(&[patch]).as_deref(),
        Some("Open the settings to continue")
    );
}

#[test]
fn copies_plain_text_across_bold_and_soft_wraps() {
    let mut patch = Patch::status("A <b>😀 文</b> B", 90);
    patch.rendered = "A 😀\n文 B".into();
    let selection = Selection::Range {
        anchor: TextPosition {
            patch: 0,
            offset: 2,
        },
        head: TextPosition {
            patch: 0,
            offset: "A 😀\n文".len(),
        },
    };
    assert_eq!(
        selection.text(std::slice::from_ref(&patch)).as_deref(),
        Some("😀 文")
    );
    assert_eq!(Selection::All.text(&[patch]).as_deref(), Some("A 😀 文 B"));
}
