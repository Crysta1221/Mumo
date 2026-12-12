//! Native virtual-desktop selection, outline, window snap, and size badge.

#[cfg(windows)]
#[path = "select/preview.rs"]
mod preview;

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::sync::Once;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{
        BLACK_BRUSH, BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, ClientToScreen,
        CreateFontW, CreateSolidBrush, DEFAULT_CHARSET,
        DEFAULT_PITCH, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint,
        FW_SEMIBOLD, FillRect, GetDC, GetMonitorInfoW, GetStockObject,
        GetTextExtentPoint32W, HFONT, IntersectRect, InvalidateRect,
        MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromRect,
        OUT_DEFAULT_PRECIS, PAINTSTRUCT, PtInRect, ReleaseDC, ScreenToClient,
        SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_LBUTTON, VK_RBUTTON,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GW_HWNDNEXT, GWL_EXSTYLE, GetClassNameW, GetCursorPos, GetSystemMetrics,
        GetWindow, GetWindowLongW, HTTRANSPARENT, HWND_TOPMOST, IDC_ARROW, IDC_CROSS,
        IsWindowVisible, IsZoomed, KillTimer, LWA_ALPHA, LoadCursorW, MA_NOACTIVATE,
        RegisterClassExW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_SWAPBUTTON, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetTimer, SetWindowDisplayAffinity,
        SetWindowPos, ShowWindow,
        WDA_EXCLUDEFROMCAPTURE, WM_CANCELMODE, WM_CAPTURECHANGED, WM_DISPLAYCHANGE, WM_ERASEBKGND,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCHITTEST, WM_PAINT,
        WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };
    use windows::core::{PCWSTR, w};

    use super::super::state::{Region, WindowAnchor};
    use super::preview::{Frame, Preview};

    const SELECT_CLASS: PCWSTR = w!("MumoSnapshotSelect");
    const DIM_CLASS: PCWSTR = w!("MumoSnapshotDim");
    const BADGE_CLASS: PCWSTR = w!("MumoSnapshotBadge");

    const INPUT_ALPHA: u8 = 1;
    const MIN_SELECTION_PX: i32 = 12;
    const MIN_PREVIEW_PX: i32 = 10;
    const BADGE_BG: u32 = 0x0024_1E1E;
    const BADGE_BORDER: u32 = 0x0048_3E3E;
    const BADGE_FG: u32 = 0x00F5_F5F5;
    const DRAG_TIMER: usize = 1;
    const DRAG_TIMER_MS: u32 = 10;
    const PREVIEW_INTERVAL: Duration = Duration::from_millis(8);

    static REGISTER_CLASSES: Once = Once::new();
    static OWN_HWNDS: [AtomicIsize; 3] = [const { AtomicIsize::new(0) }; 3];

    #[derive(Default)]
    struct SelectUi {
        select: isize,
        dim: isize,
        preview: Option<Preview>,
        badge: isize,
        drag: Option<Drag>,
        drag_preview: Option<RECT>,
        hover_rect: Option<(i32, i32, i32, i32)>, // client coords relative to select origin
        hover_screen_bounds: Option<RECT>,
        hover_hwnd: isize,
        badge_text: Vec<u16>,
        badge_font: Option<BadgeFont>,
    }

    struct Drag {
        from: (i32, i32),
        to: (i32, i32),
        last_frame: Option<Instant>,
        pending: bool,
        timer_active: bool,
    }

    impl Drag {
        fn move_to(&mut self, to: (i32, i32)) {
            if self.to != to {
                self.to = to;
                self.pending = true;
            }
        }
    }

    struct BadgeFont {
        dpi: i32,
        handle: HFONT,
    }

    impl Drop for BadgeFont {
        fn drop(&mut self) {
            unsafe {
                let _ = DeleteObject(self.handle.into());
            }
        }
    }

    thread_local! {
        static SELECT: RefCell<SelectUi> = RefCell::new(SelectUi::default());
    }

    fn set_own_hwnds(handles: [isize; 3]) {
        for (slot, handle) in OWN_HWNDS.iter().zip(handles) {
            slot.store(handle, Ordering::Relaxed);
        }
    }

    fn is_own_snapshot_window(hwnd: HWND) -> bool {
        let raw = hwnd.0 as isize;
        if raw == 0 {
            return false;
        }
        OWN_HWNDS
            .iter()
            .any(|slot| slot.load(Ordering::Relaxed) == raw)
            || raw == super::super::overlay::hwnd()
            || raw == super::super::overlay::frame_hwnd()
            || raw == super::super::hud_hwnd()
            || raw == super::super::PANEL_HWND.load(Ordering::Acquire)
            || raw == super::super::hotkey::hwnd_raw()
    }

    pub(crate) fn is_active() -> bool {
        SELECT.with(|ui| ui.borrow().select != 0)
    }

    pub(crate) fn frame_bounds(hwnd: HWND) -> Option<RECT> {
        let mut bounds = RECT::default();
        let ok = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut bounds as *mut RECT as *mut c_void,
                size_of::<RECT>() as u32,
            )
        }
        .is_ok();
        ok.then_some(bounds)
    }

    pub(crate) fn on_its_monitor(bounds: &RECT) -> RECT {
        unsafe {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let mon = MonitorFromRect(bounds, MONITOR_DEFAULTTONEAREST);
            let _ = GetMonitorInfoW(mon, &mut info);
            let mut visible = RECT::default();
            let _ = IntersectRect(&mut visible, bounds, &info.rcMonitor);
            visible
        }
    }

    /// Clips a snapped window to its monitor when maximized, or to the virtual desktop so windows
    /// spanning multiple monitors stay intact.
    pub(crate) fn snap_bounds(hwnd: HWND, bounds: &RECT) -> RECT {
        unsafe {
            if IsZoomed(hwnd).as_bool() {
                return on_its_monitor(bounds);
            }
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            let virtual_rect = RECT {
                left: vx,
                top: vy,
                right: vx + vw,
                bottom: vy + vh,
            };
            let mut visible = RECT::default();
            let _ = IntersectRect(&mut visible, bounds, &virtual_rect);
            visible
        }
    }

    fn is_desktop(hwnd: HWND) -> bool {
        let mut name = [0u16; 32];
        let len = unsafe { GetClassNameW(hwnd, &mut name) } as usize;
        matches!(
            String::from_utf16_lossy(&name[..len]).as_str(),
            "Progman" | "WorkerW"
        )
    }

    pub(crate) fn is_cloaked(hwnd: HWND) -> bool {
        let mut cloaked: u32 = 0;
        unsafe {
            let _ = DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut c_void,
                size_of::<u32>() as u32,
            );
        }
        cloaked != 0
    }

    /// True when `hwnd` is a visible, non-transparent, non-cloaked target window (excluding
    /// fullscreen layered/noactivate game overlays).
    unsafe fn is_solid(hwnd: HWND) -> bool {
        unsafe {
            if is_own_snapshot_window(hwnd) || is_desktop(hwnd) {
                return false;
            }
            if !IsWindowVisible(hwnd).as_bool() || is_cloaked(hwnd) {
                return false;
            }
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if style & WS_EX_TRANSPARENT.0 != 0 {
                return false;
            }
            let overlay_mask = WS_EX_LAYERED.0 | WS_EX_NOACTIVATE.0;
            if style & overlay_mask == overlay_mask
                && let Some(bounds) = frame_bounds(hwnd)
            {
                let clipped = on_its_monitor(&bounds);
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                let _ = GetMonitorInfoW(
                    MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST),
                    &mut info,
                );
                let area =
                    |r: &RECT| (r.right - r.left).max(0) as i64 * (r.bottom - r.top).max(0) as i64;
                if area(&clipped) * 100 >= area(&info.rcMonitor) * 95 {
                    return false;
                }
            }
            true
        }
    }

    unsafe fn window_at(below: HWND, pt: POINT) -> Option<(HWND, RECT)> {
        unsafe {
            let mut hwnd = GetWindow(below, GW_HWNDNEXT).ok()?;
            while !hwnd.is_invalid() {
                if is_solid(hwnd)
                    && let Some(bounds) = frame_bounds(hwnd)
                    && PtInRect(&bounds, pt).as_bool()
                {
                    return Some((hwnd, bounds));
                }
                match GetWindow(hwnd, GW_HWNDNEXT) {
                    Ok(next) => hwnd = next,
                    Err(_) => break,
                }
            }
            None
        }
    }

    fn dpi_at_region(r: &RECT) -> i32 {
        let center = POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        };
        let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
        unsafe {
            let mon = MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST);
            let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        }
        dpi_x.max(96) as i32
    }

    fn draw_preview(frame: Frame) {
        SELECT.with(|ui| {
            let mut ui = ui.borrow_mut();
            let hwnd = HWND(ui.dim as *mut c_void);
            if let Some(preview) = &mut ui.preview
                && let Err(error) = preview.draw(hwnd, frame)
            {
                eprintln!("[snapshot] cannot present selection preview: {error}");
            }
        });
    }

    fn badge_font(dpi: i32) -> HFONT {
        SELECT.with(|ui| {
            let mut ui = ui.borrow_mut();
            if let Some(font) = &ui.badge_font
                && font.dpi == dpi
            {
                return font.handle;
            }
            let handle = unsafe {
                CreateFontW(
                    -(12 * dpi / 96),
                    0,
                    0,
                    0,
                    FW_SEMIBOLD.0 as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    DEFAULT_PITCH.0 as u32,
                    w!("Segoe UI"),
                )
            };
            ui.badge_font = Some(BadgeFont { dpi, handle });
            handle
        })
    }

    unsafe fn place_badge(badge: HWND, screen: Option<(RECT, i32)>) {
        if badge.is_invalid() {
            return;
        }
        let Some((r, dpi)) = screen else {
            unsafe {
                if IsWindowVisible(badge).as_bool() {
                    let _ = ShowWindow(badge, SW_HIDE);
                }
            }
            return;
        };
        let w = (r.right - r.left).max(0);
        let h = (r.bottom - r.top).max(0);
        let label: Vec<u16> = format!("{w} × {h}").encode_utf16().collect();
        let font = badge_font(dpi);
        let pad_x = 8 * dpi / 96;
        let pad_y = 4 * dpi / 96;
        let gap = 6 * dpi / 96;

        unsafe {
            let hdc = GetDC(Some(badge));
            let old = SelectObject(hdc, font.into());
            let mut size = SIZE::default();
            let _ = GetTextExtentPoint32W(hdc, &label, &mut size);
            let _ = SelectObject(hdc, old);
            let _ = ReleaseDC(Some(badge), hdc);

            let badge_w = size.cx + pad_x * 2;
            let badge_h = size.cy + pad_y * 2;

            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut info);
            let mon = info.rcMonitor;

            let mut bx = (r.right - badge_w).clamp(
                mon.left + gap,
                (mon.right - badge_w - gap).max(mon.left + gap),
            );
            let mut by = r.bottom + gap;
            if by + badge_h > mon.bottom - gap {
                by = r.top - badge_h - gap;
            }
            if by < mon.top + gap {
                by = (r.bottom - badge_h - gap).max(mon.top + gap);
                bx = (r.right - badge_w - gap).max(mon.left + gap);
            }

            SELECT.with(|ui| ui.borrow_mut().badge_text = label);
            let (after, flags) = if IsWindowVisible(badge).as_bool() {
                (None, SWP_NOACTIVATE | SWP_NOZORDER)
            } else {
                (Some(below_hud()), SWP_NOACTIVATE | SWP_SHOWWINDOW)
            };
            let _ = SetWindowPos(badge, after, bx, by, badge_w, badge_h, flags);
            let _ = InvalidateRect(Some(badge), None, false);
        }
    }

    fn below_hud() -> HWND {
        let hud = HWND(super::super::hud_hwnd() as *mut c_void);
        if !hud.is_invalid() && unsafe { IsWindowVisible(hud).as_bool() } {
            hud
        } else {
            HWND_TOPMOST
        }
    }

    fn selection_rect(from: (i32, i32), to: (i32, i32)) -> RECT {
        RECT {
            left: from.0.min(to.0),
            top: from.1.min(to.1),
            right: from.0.max(to.0),
            bottom: from.1.max(to.1),
        }
    }

    fn drag_preview_rect(rect: RECT, dpi: i32) -> RECT {
        let minimum = MIN_PREVIEW_PX * dpi / 96;
        // Keep the outline visible around the cursor from button-down and through thin drags.
        let pad_x = (minimum - (rect.right - rect.left)).max(0);
        let pad_y = (minimum - (rect.bottom - rect.top)).max(0);
        RECT {
            left: rect.left - pad_x / 2,
            right: rect.right + (pad_x + 1) / 2,
            top: rect.top - pad_y / 2,
            bottom: rect.bottom + (pad_y + 1) / 2,
        }
    }

    fn meets_selection_minimum(rect: &RECT, dpi: i32) -> bool {
        let min_px = MIN_SELECTION_PX * dpi / 96;
        rect.right - rect.left >= min_px && rect.bottom - rect.top >= min_px
    }

    fn offset_rect(rect: RECT, origin: POINT) -> RECT {
        RECT {
            left: rect.left + origin.x,
            top: rect.top + origin.y,
            right: rect.right + origin.x,
            bottom: rect.bottom + origin.y,
        }
    }

    unsafe fn update_drag_preview(hwnd: HWND, from: (i32, i32), to: (i32, i32)) {
        let selection = selection_rect(from, to);
        let mut origin = POINT::default();
        let _ = unsafe { ClientToScreen(hwnd, &mut origin) };
        let screen = offset_rect(selection, origin);
        let dpi = dpi_at_region(&screen);
        let preview = drag_preview_rect(selection, dpi);
        let (changed, badge) = SELECT.with(|ui| {
            let mut ui = ui.borrow_mut();
            (ui.drag_preview.replace(preview) != Some(preview), ui.badge)
        });
        draw_preview(Frame::new(preview, dpi, true));
        if changed {
            unsafe {
                place_badge(
                    HWND(badge as *mut c_void),
                    meets_selection_minimum(&screen, dpi).then_some((screen, dpi)),
                );
            }
        }
    }

    unsafe fn render_pending_drag(hwnd: HWND) {
        let motion = SELECT.with(|ui| {
            let mut ui = ui.borrow_mut();
            let drag = ui.drag.as_mut()?;
            if !drag.pending
                || (drag.timer_active
                    && drag
                        .last_frame
                        .is_some_and(|frame| frame.elapsed() < PREVIEW_INTERVAL))
            {
                return None;
            }
            drag.pending = false;
            drag.last_frame = Some(Instant::now());
            Some((drag.from, drag.to))
        });
        if let Some((from, to)) = motion {
            unsafe { update_drag_preview(hwnd, from, to) };
        }
    }

    unsafe fn tick_drag(hwnd: HWND) {
        if SELECT.with(|ui| ui.borrow().drag.is_some()) {
            // The non-activating selector may miss move or release messages over a HUD or
            // another window. Sample the pointer and button as long as this drag is active.
            let mut pointer = POINT::default();
            if unsafe {
                GetCursorPos(&mut pointer).is_ok() && ScreenToClient(hwnd, &mut pointer).as_bool()
            } {
                let to = (pointer.x, pointer.y);
                if !selection_button_is_down() {
                    unsafe { finish_select(hwnd, to) };
                    return;
                }
                SELECT.with(|ui| {
                    if let Some(drag) = ui.borrow_mut().drag.as_mut() {
                        drag.move_to(to);
                    }
                });
            }
        }
        unsafe { render_pending_drag(hwnd) };
    }

    fn lparam_xy(lparam: LPARAM) -> (i32, i32) {
        (
            (lparam.0 & 0xFFFF) as i16 as i32,
            ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
        )
    }

    fn selection_button_is_down() -> bool {
        let button = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        (unsafe { GetAsyncKeyState(i32::from(button.0)) }) < 0
    }

    unsafe fn update_hover(select: HWND, force: bool) {
        unsafe {
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            let mut origin = POINT::default();
            let _ = ClientToScreen(select, &mut origin);

            let found = window_at(select, cursor);
            let visible = found.map(|(hwnd, bounds)| (hwnd, snap_bounds(hwnd, &bounds), bounds));
            let new_client = visible.map(|(_, r, _)| {
                (
                    r.left - origin.x,
                    r.top - origin.y,
                    r.right - origin.x,
                    r.bottom - origin.y,
                )
            });

            let changed = SELECT.with(|ui| {
                let mut ui = ui.borrow_mut();
                let changed = ui.hover_rect != new_client;
                ui.hover_rect = new_client;
                ui.hover_hwnd = visible.map_or(0, |(hwnd, _, _)| hwnd.0 as isize);
                ui.hover_screen_bounds = visible.map(|(_, _, bounds)| bounds);
                changed
            });
            if changed || force {
                let frame = visible.map_or_else(Frame::default, |(_, rect, _)| {
                    let local = offset_rect(rect, POINT { x: -origin.x, y: -origin.y });
                    Frame::new(local, dpi_at_region(&rect), false)
                });
                draw_preview(frame);
            }
        }
    }

    fn destroy_windows() {
        let handles = SELECT.with(|ui| {
            let mut ui = ui.borrow_mut();
            let handles = [ui.badge, ui.select, ui.dim];
            *ui = SelectUi::default();
            handles
        });
        set_own_hwnds([0; 3]);
        unsafe {
            let _ = ReleaseCapture();
            for raw in handles {
                if raw != 0 {
                    let _ = DestroyWindow(HWND(raw as *mut c_void));
                }
            }
        }
    }

    unsafe fn finish_select(hwnd: HWND, to: (i32, i32)) {
        let (from, hover_screen, hover_hwnd) = SELECT.with(|ui| {
            let mut ui = ui.borrow_mut();
            (
                ui.drag.take().map(|drag| drag.from),
                ui.hover_rect.map(|(l, t, r, b)| RECT {
                    left: l,
                    top: t,
                    right: r,
                    bottom: b,
                }),
                ui.hover_hwnd,
            )
        });
        let Some(from) = from else {
            return;
        };
        let rect = selection_rect(from, to);
        let mut origin = POINT::default();
        unsafe {
            let _ = ClientToScreen(hwnd, &mut origin);
        }

        let screen = offset_rect(rect, origin);
        let (region, anchor) = if !meets_selection_minimum(&screen, dpi_at_region(&screen)) {
            let Some(hr) = hover_screen else {
                destroy_windows();
                super::super::on_select_cancelled();
                return;
            };
            let region = Region {
                x: hr.left + origin.x,
                y: hr.top + origin.y,
                w: hr.right - hr.left,
                h: hr.bottom - hr.top,
            };
            let anchor = (hover_hwnd != 0).then(|| {
                let dpi = unsafe { GetDpiForWindow(HWND(hover_hwnd as *mut c_void)) }.max(96);
                WindowAnchor {
                    hwnd: hover_hwnd,
                    whole: true,
                    dx: 0,
                    dy: 0,
                    dpi,
                }
            });
            (region, anchor)
        } else {
            let region = Region {
                x: rect.left + origin.x,
                y: rect.top + origin.y,
                w: rect.right - rect.left,
                h: rect.bottom - rect.top,
            };
            let centre = POINT {
                x: region.x + region.w / 2,
                y: region.y + region.h / 2,
            };
            let anchor = unsafe { window_at(hwnd, centre) }.and_then(|(win, bounds)| {
                let inside = region.x >= bounds.left
                    && region.y >= bounds.top
                    && region.x + region.w <= bounds.right
                    && region.y + region.h <= bounds.bottom;
                inside.then(|| {
                    let dpi = unsafe { GetDpiForWindow(win) }.max(96);
                    WindowAnchor {
                        hwnd: win.0 as isize,
                        whole: false,
                        dx: region.x - bounds.left,
                        dy: region.y - bounds.top,
                        dpi,
                    }
                })
            });
            (region, anchor)
        };

        if region.w <= 0 || region.h <= 0 {
            destroy_windows();
            super::super::on_select_cancelled();
            return;
        }
        super::super::on_select_finished(region, anchor);
    }

    unsafe fn reset_drag(hwnd: HWND) {
        let (had_drag, badge_raw) = SELECT.with(|ui| {
            let mut ui = ui.borrow_mut();
            let had = ui.drag.take().is_some();
            if had {
                ui.hover_rect = None;
                ui.drag_preview = None;
            }
            (had, ui.badge)
        });
        if !had_drag {
            return;
        }
        unsafe {
            let _ = KillTimer(Some(hwnd), DRAG_TIMER);
            let _ = ShowWindow(HWND(badge_raw as *mut c_void), SW_HIDE);
            update_hover(hwnd, true);
        }
    }

    unsafe fn cancel_mouse_mode(hwnd: HWND, button_down: bool) {
        let polling = SELECT.with(|ui| ui.borrow().drag.as_ref().is_some_and(|d| d.timer_active));
        unsafe {
            if !polling || !button_down {
                reset_drag(hwnd);
            }
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
        }
    }

    unsafe extern "system" fn select_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN => unsafe {
                let at = lparam_xy(lparam);
                SetCapture(hwnd);
                let timer_active = SetTimer(Some(hwnd), DRAG_TIMER, DRAG_TIMER_MS, None) != 0;
                SELECT.with(|ui| {
                    ui.borrow_mut().drag = Some(Drag {
                        from: at,
                        to: at,
                        last_frame: None,
                        pending: false,
                        timer_active,
                    });
                });
                update_drag_preview(hwnd, at, at);
                super::super::on_select_drag_started();
                LRESULT(0)
            },
            WM_MOUSEMOVE => unsafe {
                let dragging = SELECT.with(|ui| {
                    let mut ui = ui.borrow_mut();
                    let Some(drag) = ui.drag.as_mut() else {
                        return false;
                    };
                    drag.move_to(lparam_xy(lparam));
                    true
                });
                if dragging {
                    render_pending_drag(hwnd);
                } else {
                    update_hover(hwnd, false);
                }
                LRESULT(0)
            },
            WM_TIMER if wparam.0 == DRAG_TIMER => {
                unsafe { tick_drag(hwnd) };
                LRESULT(0)
            }
            WM_LBUTTONUP => unsafe {
                finish_select(hwnd, lparam_xy(lparam));
                LRESULT(0)
            },
            WM_RBUTTONUP => {
                destroy_windows();
                super::super::on_select_cancelled();
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                if SELECT.with(|ui| ui.borrow().drag.as_ref().is_some_and(|d| !d.timer_active)) {
                    unsafe { reset_drag(hwnd) };
                }
                LRESULT(0)
            }
            WM_CANCELMODE => {
                unsafe { cancel_mouse_mode(hwnd, selection_button_is_down()) };
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                destroy_windows();
                super::super::on_select_cancelled();
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    unsafe extern "system" fn preview_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    unsafe extern "system" fn badge_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => unsafe {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut client = RECT::default();
                let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut client);
                let border_brush = CreateSolidBrush(COLORREF(BADGE_BORDER));
                let _ = FillRect(hdc, &client, border_brush);
                let _ = DeleteObject(border_brush.into());

                let inner = RECT {
                    left: client.left + 1,
                    top: client.top + 1,
                    right: (client.right - 1).max(client.left),
                    bottom: (client.bottom - 1).max(client.top),
                };
                let bg_brush = CreateSolidBrush(COLORREF(BADGE_BG));
                let _ = FillRect(hdc, &inner, bg_brush);
                let _ = DeleteObject(bg_brush.into());

                let (mut text, font) = SELECT.with(|ui| {
                    let ui = ui.borrow();
                    (
                        ui.badge_text.clone(),
                        ui.badge_font.as_ref().map(|font| font.handle),
                    )
                });
                if !text.is_empty()
                    && let Some(font) = font
                {
                    let old = SelectObject(hdc, font.into());
                    SetBkMode(hdc, TRANSPARENT);
                    SetTextColor(hdc, COLORREF(BADGE_FG));
                    let mut text_rect = inner;
                    DrawTextW(
                        hdc,
                        &mut text,
                        &mut text_rect,
                        DT_SINGLELINE | DT_CENTER | DT_VCENTER,
                    );
                    let _ = SelectObject(hdc, old);
                }
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            },
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    pub(crate) fn start() -> Result<(), String> {
        if is_active() {
            return Ok(());
        }
        unsafe {
            let select = open_windows(
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )?;
            update_hover(select, true);
        }
        Ok(())
    }

    unsafe fn open_windows(x: i32, y: i32, width: i32, height: i32) -> Result<HWND, String> {
        unsafe {
            let module = GetModuleHandleW(None).map_err(|e| e.to_string())?;
            REGISTER_CLASSES.call_once(|| {
                let cross = LoadCursorW(None, IDC_CROSS).unwrap_or_default();
                let arrow = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
                RegisterClassExW(&WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(select_proc),
                    hInstance: module.into(),
                    hCursor: cross,
                    hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(
                        GetStockObject(BLACK_BRUSH).0,
                    ),
                    lpszClassName: SELECT_CLASS,
                    ..Default::default()
                });
                RegisterClassExW(&WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(preview_proc),
                    hInstance: module.into(),
                    lpszClassName: DIM_CLASS,
                    ..Default::default()
                });
                RegisterClassExW(&WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(badge_proc),
                    hInstance: module.into(),
                    hCursor: arrow,
                    lpszClassName: BADGE_CLASS,
                    ..Default::default()
                });
            });

            let mut preview = Preview::new(width, height)
                .ok_or("Could not allocate the snapshot selection surface")?;
            let select = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE,
                SELECT_CLASS,
                PCWSTR::null(),
                WS_POPUP,
                x,
                y,
                width,
                height,
                None,
                None,
                Some(module.into()),
                None,
            )
            .map_err(|e| format!("選択レイヤーを作成できませんでした: {e}"))?;
            // Keep hit testing the full selection surface while the dim layer has a transparent
            // cutout. The non-activating input window must remain hit-testable during capture.
            if let Err(error) =
                SetLayeredWindowAttributes(select, COLORREF(0), INPUT_ALPHA, LWA_ALPHA)
            {
                let _ = DestroyWindow(select);
                return Err(error.to_string());
            }
            let _ = SetWindowDisplayAffinity(select, WDA_EXCLUDEFROMCAPTURE);

            let dim = CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_LAYERED
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT,
                DIM_CLASS,
                PCWSTR::null(),
                WS_POPUP,
                x,
                y,
                width,
                height,
                None,
                None,
                Some(module.into()),
                None,
            )
            .map_err(|error| {
                let _ = DestroyWindow(select);
                error.to_string()
            })?;
            if let Err(error) = preview.draw(dim, Frame::default()) {
                let _ = DestroyWindow(dim);
                let _ = DestroyWindow(select);
                return Err(error.to_string());
            }
            let _ = SetWindowDisplayAffinity(dim, WDA_EXCLUDEFROMCAPTURE);

            let badge = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                BADGE_CLASS,
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(module.into()),
                None,
            )
            .map_err(|e| {
                let _ = DestroyWindow(dim);
                let _ = DestroyWindow(select);
                format!("サイズバッジを作成できませんでした: {e}")
            })?;
            let _ = SetWindowDisplayAffinity(badge, WDA_EXCLUDEFROMCAPTURE);

            let [s_raw, dim_raw, ba_raw] = [select, dim, badge].map(|hwnd| hwnd.0 as isize);
            SELECT.with(|ui| {
                *ui.borrow_mut() = SelectUi {
                    select: s_raw,
                    dim: dim_raw,
                    preview: Some(preview),
                    badge: ba_raw,
                    ..Default::default()
                };
            });
            set_own_hwnds([s_raw, dim_raw, ba_raw]);

            let _ = SetWindowPos(
                dim,
                Some(below_hud()),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(
                select,
                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE,
            );
            Ok(select)
        }
    }

    pub(crate) fn cancel() {
        if !is_active() {
            return;
        }
        destroy_windows();
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetLayeredWindowAttributes, LAYERED_WINDOW_ATTRIBUTES_FLAGS,
            SendMessageW,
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
                GetLayeredWindowAttributes(select, None, Some(&mut alpha), Some(&mut flags))
                    .unwrap();
                assert_eq!((alpha, flags), (INPUT_ALPHA, LWA_ALPHA));
                let pixel = |x, y| SELECT.with(|ui| ui.borrow().preview.as_ref().unwrap().pixel(x, y));
                let observe = || {
                    let rect = SELECT.with(|ui| ui.borrow().drag_preview.unwrap());
                    let (l, t, r, b) = (rect.left as usize, rect.top as usize, rect.right as usize, rect.bottom as usize);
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
    }
}

#[cfg(not(windows))]
mod imp {
    pub(crate) fn is_active() -> bool {
        false
    }

    pub(crate) fn start() -> Result<(), String> {
        Err("Snapshot selection is only supported on Windows.".into())
    }

    pub(crate) fn cancel() {}
}

pub(crate) use imp::{cancel, is_active, start};
#[cfg(windows)]
pub(crate) use imp::{frame_bounds, is_cloaked, snap_bounds};
