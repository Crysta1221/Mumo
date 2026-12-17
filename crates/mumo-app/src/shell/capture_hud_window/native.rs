use gpui_kit::{
    Bounds, Pixels, Size, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
    point, px, size,
};
use mumo_core::snapshot::state::Region;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{
                DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
                DwmSetWindowAttribute,
            },
            Gdi::{
                ClientToScreen, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
                MonitorFromPoint, MonitorFromRect, MonitorFromWindow, ScreenToClient,
            },
        },
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::Result,
};

pub(super) const BAR: (f32, f32) = (576., 56.);
pub(super) const TIP: (f32, f32) = (140., 36.);
pub(super) const MENU_WIDTH: f32 = 256.;
pub(super) const TRANSLATION_WIDTH: f32 = 380.;
const ERROR_EXTRA: f32 = 110.;
pub(super) const COMPACT_WIDTH: Pixels = px(440.);
const DEFAULT_DPI: f32 = 96.;
const MENU_ANCHOR_GAP_PX: f32 = 8.;
/// The tooltip window has two logical pixels of padding above the pill.
const TOOLTIP_ANCHOR_GAP_PX: f32 = 2.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PopupKind {
    Menu,
    Tooltip,
}

pub(super) fn options((width, height): (f32, f32)) -> WindowOptions {
    WindowOptions {
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(px(width), px(height)),
        ))),
        focus: false,
        show: false,
        titlebar: None,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    }
}

pub(super) fn bar_options() -> WindowOptions {
    WindowOptions {
        is_movable: true,
        ..options(BAR)
    }
}

pub(super) fn prepare(hwnd: HWND) -> Result<()> {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let _ = SetWindowLongPtrW(
            hwnd,
            GWL_STYLE,
            style & !((WS_CAPTION | WS_THICKFRAME | WS_BORDER).0 as isize),
        );
        let extended = GetWindowLongPtrW(hwnd, GWL_EXSTYLE)
            & !((WS_EX_APPWINDOW | WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE).0
                as isize);
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            extended | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 as isize,
        );
        SetWindowSubclass(hwnd, Some(hit_test), 1, 0).ok()?;
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_HIDEWINDOW,
        )?;
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
        let no_color: u32 = 0xffff_fffe;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&raw const no_color).cast(),
            size_of::<u32>() as u32,
        );
        let corners = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corners).cast(),
            size_of_val(&corners) as u32,
        );
    }
    Ok(())
}

fn monitor_work_area(monitor: HMONITOR) -> Result<(RECT, f32)> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut dpi = 96;
    let mut dpi_y = 96;
    unsafe {
        GetMonitorInfoW(monitor, &mut info).ok()?;
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
    }
    Ok((info.rcWork, dpi as f32 / DEFAULT_DPI))
}

fn show_at(hwnd: HWND, bounds: RECT) -> Result<()> {
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    }
}

unsafe extern "system" fn hit_test(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if message == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(hit_test), id);
            return DefSubclassProc(hwnd, message, wparam, lparam);
        }
        // These detached windows own their whole frame. GPUI still receives the
        // resulting WM_SIZE and clips to exactly the same client area as Win32.
        if message == WM_NCCALCSIZE {
            return LRESULT(0);
        }
        if message == WM_MOUSEACTIVATE
            && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_NOACTIVATE.0 as isize != 0
        {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        if message == WM_NCHITTEST
            && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TRANSPARENT.0 as isize != 0
        {
            return LRESULT(HTTRANSPARENT as isize);
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

pub(super) enum BarEvent {
    PointerExit,
    MoveFinished,
}

type BarEvents = tokio::sync::mpsc::UnboundedSender<BarEvent>;

struct BarState {
    sender: BarEvents,
    hand_cursor: HCURSOR,
}

pub(super) fn observe_bar(hwnd: HWND, sender: BarEvents) -> Result<()> {
    let hand_cursor = unsafe { LoadCursorW(None, IDC_HAND)? };
    let data = Box::into_raw(Box::new(BarState {
        sender,
        hand_cursor,
    }));
    unsafe {
        if let Err(error) = SetWindowSubclass(hwnd, Some(bar_event), 2, data as usize).ok() {
            drop(Box::from_raw(data));
            return Err(error);
        }
    }
    Ok(())
}

unsafe extern "system" fn bar_event(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        match message {
            WM_SETCURSOR if lparam.0 as u16 == HTCAPTION as u16 => {
                let _ = SetCursor(Some((*(data as *const BarState)).hand_cursor));
                return LRESULT(1);
            }
            WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
                let _ = (*(data as *const BarState))
                    .sender
                    .send(BarEvent::PointerExit);
            }
            WM_EXITSIZEMOVE => {
                let _ = (*(data as *const BarState))
                    .sender
                    .send(BarEvent::MoveFinished);
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(bar_event), id);
                drop(Box::from_raw(data as *mut BarState));
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

pub(super) fn pointer_in_client(hwnd: HWND) -> bool {
    unsafe {
        let mut pointer = POINT::default();
        let mut client = RECT::default();
        GetCursorPos(&mut pointer).is_ok()
            && ScreenToClient(hwnd, &mut pointer).as_bool()
            && GetClientRect(hwnd, &mut client).is_ok()
            && pointer.x >= client.left
            && pointer.x < client.right
            && pointer.y >= client.top
            && pointer.y < client.bottom
    }
}

pub(super) fn client_size(hwnd: HWND) -> Option<Size<Pixels>> {
    unsafe {
        let mut rect = RECT::default();
        GetClientRect(hwnd, &mut rect).ok()?;
        let dpi = GetDpiForWindow(hwnd);
        let scale = DEFAULT_DPI / dpi as f32;
        (dpi > 0 && rect.right > 0 && rect.bottom > 0).then(|| {
            size(
                px(rect.right as f32 * scale),
                px(rect.bottom as f32 * scale),
            )
        })
    }
}

fn bar_height(error: bool) -> f32 {
    BAR.1 + if error { ERROR_EXTRA } else { 0. }
}

pub(super) fn present_bar(hwnd: HWND, region: Option<Region>, error: bool) -> Result<()> {
    unsafe {
        let monitor = if let Some(region) = region {
            MonitorFromRect(
                &RECT {
                    left: region.x,
                    top: region.y,
                    right: region.x + region.w,
                    bottom: region.y + region.h,
                },
                MONITOR_DEFAULTTONEAREST,
            )
        } else {
            let mut mouse = POINT::default();
            GetCursorPos(&mut mouse)?;
            MonitorFromPoint(mouse, MONITOR_DEFAULTTONEAREST)
        };
        let (work, scale) = monitor_work_area(monitor)?;
        let logical_width = BAR
            .0
            .min(((work.right - work.left) as f32 / scale - 32.).max(320.));
        let width = ((logical_width * scale).round() as i32).min(work.right - work.left);
        let height = (bar_height(error) * scale).round() as i32;
        let left = (work.left + work.right - width) / 2;
        let top = work.top + (16. * scale).round() as i32;
        show_at(
            hwnd,
            RECT {
                left,
                top,
                right: left + width,
                bottom: top + height,
            },
        )
    }
}

pub(super) fn resize_bar(hwnd: HWND, error: bool, reveal: bool) -> Result<()> {
    let mut bounds = RECT::default();
    // SAFETY: `hwnd` is a valid toolbar HWND and `bounds` is a valid out-pointer.
    unsafe { GetWindowRect(hwnd, &mut bounds)? };
    // SAFETY: `hwnd` is a valid HWND; `GetDpiForWindow` returns 0 if unavailable.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let scale = if dpi == 0 {
        1.
    } else {
        dpi as f32 / DEFAULT_DPI
    };
    let height = (bar_height(error) * scale).round() as i32;
    if reveal {
        bounds.bottom = bounds.top + height;
        show_at(hwnd, bounds)
    } else if height != bounds.bottom - bounds.top {
        // SAFETY: `hwnd` is a valid HWND; flags preserve position, z-order, and activation.
        unsafe {
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                bounds.right - bounds.left,
                height,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        }
    } else {
        Ok(())
    }
}

pub(super) fn present_popup(
    hwnd: HWND,
    bar: HWND,
    anchor: Bounds<Pixels>,
    (width, height): (f32, f32),
    kind: PopupKind,
    activate: bool,
) -> Result<()> {
    // SAFETY: `bar` is a valid toolbar HWND; `MonitorFromWindow` returns the nearest HMONITOR.
    let monitor = unsafe { MonitorFromWindow(bar, MONITOR_DEFAULTTONEAREST) };
    let (work, monitor_scale) = monitor_work_area(monitor)?;
    // SAFETY: `bar` is a valid HWND; `GetDpiForWindow` returns 0 if unavailable.
    let dpi = unsafe { GetDpiForWindow(bar) };
    let scale = if dpi == 0 {
        monitor_scale
    } else {
        dpi as f32 / DEFAULT_DPI
    };
    let mut origin = POINT::default();
    // SAFETY: `bar` is a valid HWND and `origin` is a valid in/out `POINT`.
    unsafe { ClientToScreen(bar, &mut origin).ok()? };
    let physical = |px: f32| (px * scale).round() as i32;
    let width = (width * scale).ceil() as i32;
    let height = ((height * scale).ceil() as i32).min(work.bottom - work.top);
    let is_menu = kind == PopupKind::Menu;
    let ideal_x = match kind {
        PopupKind::Menu => origin.x + physical(f32::from(anchor.left())),
        PopupKind::Tooltip => origin.x + physical(f32::from(anchor.center().x)) - width / 2,
    };
    let (left, width) = popup_horizontal_bounds(ideal_x, width, work.left, work.right);
    let offset = match kind {
        PopupKind::Menu => MENU_ANCHOR_GAP_PX,
        PopupKind::Tooltip => TOOLTIP_ANCHOR_GAP_PX,
    };
    let below = origin.y + physical(f32::from(anchor.bottom()) + offset);
    let above = origin.y + physical(f32::from(anchor.top()) - offset) - height;
    let top = if below + height > work.bottom && above >= work.top {
        above
    } else {
        below.clamp(work.top, work.bottom - height)
    };

    popup_interactive(hwnd, is_menu);
    show_at(
        hwnd,
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        },
    )?;
    if activate {
        // SAFETY: `hwnd` is a valid visible popup HWND.
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
    }
    Ok(())
}

pub(super) fn popup_interactive(hwnd: HWND, interactive: bool) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let flags = (WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0 as isize;
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            if interactive {
                style & !flags
            } else {
                style | flags
            },
        );
    }
}

pub(super) fn visibility(hwnd: HWND, visible: bool) {
    unsafe {
        let _ = ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}

fn popup_horizontal_bounds(ideal: i32, width: i32, left: i32, right: i32) -> (i32, i32) {
    let width = width.min(right - left);
    (ideal.clamp(left, right - width), width)
}

#[cfg(test)]
mod popup_tests {
    use super::*;

    #[test]
    fn popup_keeps_its_width_at_monitor_edges() {
        assert_eq!(popup_horizontal_bounds(-100, 380, -1920, 0), (-380, 380));
        assert_eq!(popup_horizontal_bounds(-20, 380, 0, 320), (0, 320));
    }
}
