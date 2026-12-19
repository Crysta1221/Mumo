use super::popup_horizontal_bounds;

#[test]
fn popup_keeps_its_width_at_monitor_edges() {
    assert_eq!(popup_horizontal_bounds(-100, 380, -1920, 0), (-380, 380));
    assert_eq!(popup_horizontal_bounds(-20, 380, 0, 320), (0, 320));
}
