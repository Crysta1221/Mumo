use super::*;
use gpui_kit::{div, relative};

#[test]
fn roles_set_absolute_line_height_over_compact_controls() {
    for (role, size, line_height) in [
        (TextRole::InteractiveItem, 14., 21.),
        (TextRole::Helper, 12., 17.),
        (TextRole::CompactBadge, 11., 15.),
        (TextRole::Body, 16., 24.),
        (TextRole::SupportingProse, 15., 24.),
        (TextRole::ResultBullet, 14., 24.),
        (TextRole::CardTab, 13., 20.),
    ] {
        let mut element = div().line_height(relative(1.)).text_role(role);
        let text = &element.style().text;
        assert_eq!(text.font_size, Some(px(size).into()));
        assert_eq!(text.line_height, Some(px(line_height).into()));
    }
}

#[test]
fn scaled_text_keeps_size_and_line_height_in_sync() {
    let mut element = TextRole::Tooltip.apply_scaled(div(), 0.75);
    let text = &element.style().text;
    assert_eq!(text.font_size, Some(px(9.).into()));
    assert_eq!(text.line_height, Some(px(12.).into()));
}
