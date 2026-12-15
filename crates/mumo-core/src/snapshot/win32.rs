//! Shared Win32 helpers for Snapshot overlay and selection windows.

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromRect};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, IsWindowVisible};

use super::state::Region;

/// Returns the HUD window handle when visible so snapshot windows stack just beneath it,
/// falling back to `HWND_TOPMOST`.
pub(super) fn below_hud() -> HWND {
    let hud = HWND(super::hud_hwnd() as *mut c_void);
    if !hud.is_invalid() && unsafe { IsWindowVisible(hud).as_bool() } {
        hud
    } else {
        HWND_TOPMOST
    }
}

/// Returns the effective horizontal DPI (at least 96) for the monitor containing `rect`.
pub(super) fn dpi_at_rect(rect: &RECT) -> i32 {
    let rect = RECT {
        left: rect.left,
        top: rect.top,
        right: rect.right.max(rect.left + 1),
        bottom: rect.bottom.max(rect.top + 1),
    };
    let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
    unsafe {
        let mon = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
    }
    dpi_x.max(96) as i32
}

/// Returns the effective horizontal DPI (at least 96) for the monitor containing `region`.
pub(super) fn dpi_at_region(region: Region) -> i32 {
    dpi_at_rect(&RECT {
        left: region.x,
        top: region.y,
        right: region.x + region.w.max(1),
        bottom: region.y + region.h.max(1),
    })
}

/// Encodes `s` as a NUL-terminated UTF-16 buffer for Win32 wide-string APIs.
pub(super) fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
