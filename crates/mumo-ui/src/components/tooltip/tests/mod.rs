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
