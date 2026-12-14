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
