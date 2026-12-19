use super::*;

#[test]
fn reveal_moves_only_enough_to_show_the_label_and_input() {
    assert_eq!(reveal_delta(px(70.), px(90.), px(100.), px(400.)), px(72.));
    assert_eq!(reveal_delta(px(200.), px(220.), px(100.), px(400.)), px(0.));
    assert_eq!(
        reveal_delta(px(440.), px(460.), px(100.), px(400.)),
        px(-80.)
    );
}
