use super::*;

#[test]
fn wrapped_selection_paints_first_full_middle_and_last_lines() {
    use gpui_kit::px;
    let bounds = Bounds::from_corners(point(px(10.), px(20.)), point(px(210.), px(100.)));
    let actual = selection_quads(
        point(px(75.), px(20.)),
        point(px(60.), px(60.)),
        bounds,
        px(20.),
    );
    assert_eq!(
        actual.map(|quad| quad.map(|b| (b.left(), b.top(), b.right(), b.bottom()))),
        [
            Some((px(75.), px(20.), px(210.), px(40.))),
            Some((px(10.), px(40.), px(210.), px(60.))),
            Some((px(10.), px(60.), px(60.), px(80.))),
        ]
    );
}
