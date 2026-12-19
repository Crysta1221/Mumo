use super::{ScreenToast, ToastTone};

#[test]
fn replacing_feedback_keeps_the_screen_but_navigation_invalidates_it() {
    let mut toast = ScreenToast::default();
    let request_screen = toast.screen;
    toast.show(ToastTone::Error, "Invalid URL");
    let first = toast.message.as_ref().unwrap().id;
    toast.show(ToastTone::Success, "Connected");
    assert_ne!(toast.message.as_ref().unwrap().id, first);
    assert_eq!(toast.screen, request_screen);

    toast.change_screen();
    assert!(toast.message.is_none());
    assert_ne!(toast.screen, request_screen);

    toast.show(ToastTone::Error, "Could not save model choices");
    assert_eq!(toast.message.as_ref().unwrap().tone, ToastTone::Error);
}

#[test]
fn startup_routes_by_saved_connection_and_translation() {
    use super::{Step, validate_start};

    assert_eq!(validate_start(false, false, false), Some(Step::Welcome));
    assert_eq!(validate_start(true, false, false), Some(Step::Providers));
    assert_eq!(validate_start(true, true, false), Some(Step::Models));
    assert_eq!(validate_start(false, true, true), None);
    assert_eq!(validate_start(true, true, true), None);
}

#[test]
fn provider_layout_keeps_recommended_rows_visible_without_scrolling_the_page() {
    use super::{StageLayout, TextRole};
    use crate::components::button::DEFAULT_BUTTON_HEIGHT;

    let heading =
        12. + TextRole::StepHeading.line_height() + 7. + TextRole::UiBody.line_height() + 18.;
    let actions = 20. + DEFAULT_BUTTON_HEIGHT + 18. + 21.;
    for (height, minimum_rows) in [(520., 3.), (640., 4.), (718., 5.), (1080., 5.)] {
        let layout = StageLayout::below_caption(height - 36.);
        let occupied =
            36. + 2. * layout.inset + layout.art_height + heading + layout.list_height + actions;
        assert!(occupied <= height, "content overflows at {height}px");
        assert!(
            layout.list_height >= minimum_rows * 64. + 2.,
            "not enough space for {minimum_rows} full rows and both borders at {height}px"
        );
        assert!(layout.art_height <= 156.);
        assert!(layout.list_height <= 322.);
    }
}

#[test]
fn language_step_sits_between_welcome_and_appearance() {
    use super::Step;

    assert_eq!(Step::from_index(Step::Welcome.index() + 1), Step::Language);
    assert_eq!(
        Step::from_index(Step::Language.index() + 1),
        Step::Appearance
    );
    for (index, step) in Step::ALL.into_iter().enumerate() {
        assert_eq!(step.index(), index);
        assert_eq!(Step::from_index(index), step);
    }
}
