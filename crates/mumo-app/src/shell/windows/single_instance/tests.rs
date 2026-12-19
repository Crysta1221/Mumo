use super::*;
use windows::Win32::UI::{
    Shell::GetWindowSubclass,
    WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
    },
};

struct MessageWindow(HWND);

impl Drop for MessageWindow {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

#[test]
fn wake_handler_registers_without_a_tray_icon() {
    // A message-only test window is never shown and does not become active.
    let window = MessageWindow(unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!(""),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
        .expect("create a message-only test window")
    });
    let message = WM_APP + 1;
    attach_wake_handler(window.0, message).unwrap();
    let mut installed_message = 0;
    let registered = unsafe {
        GetWindowSubclass(
            window.0,
            Some(wake_subclass),
            WAKE_SUBCLASS_ID,
            Some(&mut installed_message),
        )
    };
    assert!(registered.as_bool());
    assert_eq!(installed_message, message as usize);
}
