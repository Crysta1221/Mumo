use super::*;
use gpui_kit::{point, size};

#[test]
fn accepts_movement_across_the_gap_beside_or_above_a_trigger() {
    let trigger = Bounds::new(point(px(40.), px(60.)), size(px(20.), px(20.)));
    let above = Bounds::new(point(px(25.), px(36.)), size(px(50.), px(20.)));
    let right = Bounds::new(point(px(64.), px(60.)), size(px(50.), px(20.)));
    assert!(in_hover_gap(trigger, above, point(px(50.), px(58.))));
    assert!(in_hover_gap(trigger, right, point(px(62.), px(70.))));
    assert!(!in_hover_gap(trigger, above, point(px(86.), px(58.))));
}

#[test]
fn popup_width_leaves_positioner_margins_even_in_a_narrow_window() {
    assert_eq!(tooltip_max_width(px(900.)), px(320.));
    assert_eq!(tooltip_max_width(px(250.)), px(242.));
    assert_eq!(tooltip_max_width(px(5.)), px(0.));
}

#[test]
fn label_can_shrink_and_wrap_inside_the_tooltip_row() {
    let mut label = tooltip_label("A long tooltip label".into());
    let style = label.style();
    assert_eq!(style.min_size.width, Some(px(0.).into()));
    assert_eq!(style.text.white_space, Some(gpui_kit::WhiteSpace::Normal));
}
