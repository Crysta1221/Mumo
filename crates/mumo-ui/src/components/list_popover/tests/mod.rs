use super::*;

#[test]
fn list_uses_the_preferred_side_when_it_fits() {
    let viewport = Bounds::new(point(px(0.), px(36.)), size(px(640.), px(604.)));
    let trigger = Bounds::new(point(px(20.), px(410.)), size(px(136.), px(32.)));
    assert_eq!(
        fit_list(Anchor::BottomLeft, px(349.), trigger, viewport),
        (Anchor::BottomLeft, px(358.)),
    );
}

#[test]
fn list_flips_and_fits_the_larger_side_in_a_short_window() {
    let viewport = Bounds::new(point(px(0.), px(36.)), size(px(640.), px(484.)));
    let trigger = Bounds::new(point(px(20.), px(206.)), size(px(136.), px(32.)));
    assert_eq!(
        fit_list(Anchor::BottomRight, px(349.), trigger, viewport),
        (Anchor::TopRight, px(266.)),
    );
}

#[test]
fn filtering_preserves_group_headers_and_virtual_row_offsets() {
    let items = vec![
        PopoverItem::new("a", "Alpha").with_group("Provider A"),
        PopoverItem::new("b", "Beta").with_group("Provider A"),
        PopoverItem::new("c", "Gamma").with_group("Provider C"),
    ];
    let full = VisibleItems::new(&items, "");
    assert_eq!(full.rows[1].top, 60.);
    assert_eq!(full.rows[2].top, 96.);
    assert_eq!(full.height, 160.);
    let filtered = VisibleItems::new(&items, "gamma");
    assert_eq!(filtered.position(&items, "c"), Some(0));
    assert_eq!(filtered.rows[0].header, 24.);
    assert_eq!(filtered.height, 60.);
}
