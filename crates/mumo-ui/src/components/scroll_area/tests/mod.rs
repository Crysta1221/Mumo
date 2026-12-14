use super::*;

#[test]
fn wheel_delta_preserves_the_active_axis_and_stops_at_the_edge() {
    let max = point(px(200.), px(400.));
    let current = point(px(-40.), px(-50.));
    let diagonal = point(px(-180.), px(-60.));
    assert_eq!(
        wheel_target(current, diagonal, max, true),
        point(px(-200.), px(-50.))
    );
    assert_eq!(
        wheel_target(current, diagonal, max, false),
        point(px(-40.), px(-110.))
    );
    assert_eq!(
        wheel_target(current, point(px(0.), px(90.)), max, true),
        point(px(-40.), px(0.))
    );
}
