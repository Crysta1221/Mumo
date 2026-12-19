use super::*;

#[test]
fn transcript_follows_only_when_near_the_previous_bottom() {
    assert!(should_follow(px(400.), px(-320.)));
    assert!(!should_follow(px(400.), px(-319.)));
    assert!(should_follow(px(0.), px(0.)));
}

#[test]
fn compact_chat_stays_opaque_without_hiding_the_parent() {
    for presence in [0., 0.25, 0.5, 1.] {
        assert_eq!(chat_layers(0., presence), (1., 1.));
    }
}

#[test]
fn expanded_chat_takes_over_the_pane_and_restores_the_parent_on_close() {
    assert_eq!(chat_layers(0.25, 1.), (0.5, 1.));
    assert_eq!(chat_layers(0.5, 1.), (0., 1.));
    assert_eq!(chat_layers(0.75, 1.), (0., 0.5));
    assert_eq!(chat_layers(1., 1.), (0., 0.));
    assert_eq!(chat_layers(1., 0.), (1., 0.));
}

#[test]
fn follows_resize_through_the_final_frame_but_not_when_idle() {
    let mut previous = None;
    for size in [(500., 392.), (600., 480.), (800., 640.), (500., 392.)] {
        assert!(panel_size_changed(&mut previous, size));
        assert!(!panel_size_changed(&mut previous, size));
    }
}
