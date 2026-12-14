use super::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetLayeredWindowAttributes, LAYERED_WINDOW_ATTRIBUTES_FLAGS, SendMessageW,
};

#[test]
fn native_preview_keeps_outline_and_cutout_together_through_capture_loss() {
    use super::super::preview::{DIM_PIXEL, DRAG_PIXEL};

    unsafe {
        // Use a private, off-screen selection surface without moving the real pointer.
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN) - 1024;
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN) - 1024;
        let select = open_windows(x, y, 160, 160).unwrap();
        let (mut alpha, mut flags) = (0, LAYERED_WINDOW_ATTRIBUTES_FLAGS::default());
        GetLayeredWindowAttributes(select, None, Some(&mut alpha), Some(&mut flags)).unwrap();
        assert_eq!((alpha, flags), (INPUT_ALPHA, LWA_ALPHA));
        let pixel = |x, y| SELECT.with(|ui| ui.borrow().preview.as_ref().unwrap().pixel(x, y));
        let observe = || {
            let rect = SELECT.with(|ui| ui.borrow().drag_preview.unwrap());
            let (l, t, r, b) = (
                rect.left as usize,
                rect.top as usize,
                rect.right as usize,
                rect.bottom as usize,
            );
            let (mx, my) = ((l + r) / 2, (t + b) / 2);
            assert_eq!(pixel(mx, my), 0);
            for (x, y) in [(l - 1, my), (r, my), (mx, t - 1), (mx, b)] {
                assert_eq!(pixel(x, y), DRAG_PIXEL);
            }
            assert_eq!(pixel(10, 10), DIM_PIXEL);
            rect
        };
        let send = |message, x: isize, y: isize| {
            SendMessageW(select, message, None, Some(LPARAM(y << 16 | x)));
        };
        send(WM_LBUTTONDOWN, 60, 60);
        let pressed = observe();
        send(WM_MOUSEMOVE, 58, 57);
        let small_drag = observe();
        assert!(small_drag.left < pressed.left);
        SendMessageW(select, WM_CAPTURECHANGED, None, None);
        cancel_mouse_mode(select, true);
        assert_eq!(observe(), small_drag);

        SELECT.with(|ui| ui.borrow_mut().drag.as_mut().unwrap().last_frame = None);
        send(WM_MOUSEMOVE, 90, 100);
        let reversed = observe();
        assert!(reversed.right > pressed.right);
        assert_eq!(pixel(51, 52), DIM_PIXEL);
        send(WM_LBUTTONUP, 98, 105);
        let closed = !is_active();
        cancel();
        assert!(closed);
    }
}

#[test]
fn pressing_and_thin_drags_get_feedback_before_the_capture_minimum() {
    let from = (200, 100);
    let point = drag_preview_rect(selection_rect(from, from), 96);
    assert_eq!(
        (point.left, point.top, point.right, point.bottom),
        (195, 95, 205, 105)
    );
    let high_dpi_point = drag_preview_rect(selection_rect(from, from), 144);
    assert_eq!(high_dpi_point.right - high_dpi_point.left, 15);
    assert_eq!(high_dpi_point.bottom - high_dpi_point.top, 15);
    assert!(!meets_selection_minimum(&selection_rect(from, from), 96));

    let to = (185, 100);
    let horizontal = drag_preview_rect(selection_rect(from, to), 96);
    assert_eq!(
        (
            horizontal.left,
            horizontal.top,
            horizontal.right,
            horizontal.bottom
        ),
        (185, 95, 200, 105)
    );
    assert!(!meets_selection_minimum(&selection_rect(from, to), 96));

    let rect = selection_rect(from, (212, 112));
    assert_eq!(drag_preview_rect(rect, 96), rect);
    assert!(meets_selection_minimum(&rect, 96));
    assert!(!meets_selection_minimum(&rect, 144));
    assert!(meets_selection_minimum(
        &selection_rect(from, (218, 118)),
        144
    ));
}
