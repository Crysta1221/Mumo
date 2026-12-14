//! Win32 premultiplied-alpha layered translation overlay using DirectWrite and Direct2D.

#[cfg(windows)]
mod selection;
#[cfg(windows)]
mod shaping;

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::sync::Once;
    use std::sync::atomic::{AtomicIsize, Ordering};

    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, BeginPaint, CombineRgn, CreateRectRgn,
        CreateSolidBrush, DeleteObject, EndPaint, GdiFlush, MONITOR_DEFAULTTONEAREST,
        MonitorFromRect, PAINTSTRUCT, PtInRect, RGN_DIFF, ScreenToClient, SetWindowRgn, UpdateWindow,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetCapture, GetKeyState, ReleaseCapture, SetCapture, VK_A, VK_C, VK_CONTROL,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, HTCLIENT, HTTRANSPARENT, HWND_TOPMOST,
        IDC_IBEAM, IsWindowVisible, LWA_ALPHA, LoadCursorW, RegisterClassExW, SW_HIDE,
        SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
        SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowPos, SetWindowTextW,
        ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WM_CANCELMODE,
        WM_CAPTURECHANGED, WM_COPY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MOUSEMOVE, WM_NCHITTEST, WM_PAINT, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };
    use windows::core::{PCWSTR, w};

    use super::super::patch::{self, Patch};
    use super::super::state::Region;
    use super::super::surface::DibSurface;
    use super::selection::{Selection, TextPosition};
    use super::shaping::DWriteRenderer;

    const CLASS_NAME: PCWSTR = w!("MumoSnapshotOverlay");
    const FRAME_CLASS_NAME: PCWSTR = w!("MumoSnapshotFrame");
    /// Same blue as the drag selection border (#3B82F6 in BGR order).
    const FRAME_COLOR: u32 = 0x00F6_823B;
    const FRAME_PX: i32 = 3;

    static REGISTER_CLASS: Once = Once::new();
    static REGISTER_FRAME_CLASS: Once = Once::new();
    static OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);
    static FRAME_HWND: AtomicIsize = AtomicIsize::new(0);

    #[derive(Default)]
    struct OverlayUi {
        hwnd: isize,
        patches: Vec<Patch>,
        selection: Option<Selection>,
        dragging: bool,
        peeking: bool,
        minimized: bool,
        origin: POINT,
        size: SIZE,
        renderer: Option<DWriteRenderer>,
        /// Window that outlines the selected region until the session ends.
        frame: isize,
        frame_region: Option<Region>,
    }

    thread_local! {
        static OVERLAY: RefCell<OverlayUi> = RefCell::new(OverlayUi::default());
    }

    pub(crate) fn hwnd() -> isize {
        OVERLAY_HWND.load(Ordering::Relaxed)
    }

    pub(crate) fn frame_hwnd() -> isize {
        FRAME_HWND.load(Ordering::Relaxed)
    }

    pub(crate) fn has_unplaced_text() -> bool {
        OVERLAY.with(|ui| {
            ui.borrow().patches.iter().any(|patch| {
                patch.h > 0 && !patch.text.is_empty() && patch.rendered.is_empty()
            })
        })
    }

    pub(crate) fn has_placed_text() -> bool {
        OVERLAY.with(|ui| ui.borrow().patches.iter().any(|patch| !patch.rendered.is_empty()))
    }

    unsafe extern "system" fn frame_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    unsafe fn ensure_frame_window() -> Option<HWND> {
        let existing = OVERLAY.with(|ui| ui.borrow().frame);
        if existing != 0 {
            return Some(HWND(existing as *mut c_void));
        }
        unsafe {
            let module = GetModuleHandleW(None).ok()?;
            REGISTER_FRAME_CLASS.call_once(|| {
                let class = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(frame_proc),
                    hInstance: module.into(),
                    hbrBackground: CreateSolidBrush(COLORREF(FRAME_COLOR)),
                    lpszClassName: FRAME_CLASS_NAME,
                    ..Default::default()
                };
                RegisterClassExW(&class);
            });
            // Layered and transparent so clicks reach the window under the frame.
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_LAYERED
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT,
                FRAME_CLASS_NAME,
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
            .ok()?;
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            let raw = hwnd.0 as isize;
            OVERLAY.with(|ui| ui.borrow_mut().frame = raw);
            FRAME_HWND.store(raw, Ordering::Relaxed);
            Some(hwnd)
        }
    }

    fn below_hud() -> HWND {
        let toolbar = HWND(super::super::hud_hwnd() as *mut c_void);
        unsafe {
            if !toolbar.is_invalid() && IsWindowVisible(toolbar).as_bool() {
                toolbar
            } else {
                HWND_TOPMOST
            }
        }
    }

    /// Places the frame around `frame_region` or hides it while selecting or minimized.
    fn apply_frame() {
        let (raw, region, shown) = OVERLAY.with(|ui| {
            let ui = ui.borrow();
            (ui.frame, ui.frame_region, !ui.minimized)
        });
        if raw == 0 {
            return;
        }
        let hwnd = HWND(raw as *mut c_void);
        let Some(region) = region.filter(|_| shown) else {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            return;
        };
        let thickness = (FRAME_PX * dpi_at_region(region) / 96).max(2);
        let (width, height) = (region.w, region.h);
        unsafe {
            let ring = CreateRectRgn(0, 0, width, height);
            if ring.is_invalid() {
                let _ = ShowWindow(hwnd, SW_HIDE);
                return;
            }
            if width > thickness * 2 && height > thickness * 2 {
                let inner =
                    CreateRectRgn(thickness, thickness, width - thickness, height - thickness);
                let result = CombineRgn(Some(ring), Some(ring), Some(inner), RGN_DIFF);
                let _ = DeleteObject(inner.into());
                if result.0 == 0 {
                    let _ = DeleteObject(ring.into());
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    return;
                }
            }
            // The system owns the region only after a successful call.
            if SetWindowRgn(hwnd, Some(ring), true) == 0 {
                let _ = DeleteObject(ring.into());
                let _ = ShowWindow(hwnd, SW_HIDE);
                return;
            }
            let _ = SetWindowPos(
                hwnd,
                Some(below_hud()),
                region.x,
                region.y,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = UpdateWindow(hwnd);
        }
    }

    /// Outlines `region` in blue until `close` ends the session.
    pub(crate) fn show_frame(region: Region) {
        if region.w <= 0 || region.h <= 0 || unsafe { ensure_frame_window() }.is_none() {
            return;
        }
        OVERLAY.with(|ui| ui.borrow_mut().frame_region = Some(region));
        apply_frame();
    }

    fn wide_z(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn ensure_window() -> Option<HWND> {
        let existing = OVERLAY.with(|ui| ui.borrow().hwnd);
        if existing != 0 {
            return Some(HWND(existing as *mut c_void));
        }
        unsafe {
            let module = GetModuleHandleW(None).ok()?;
            REGISTER_CLASS.call_once(|| {
                let cursor = LoadCursorW(None, IDC_IBEAM).unwrap_or_default();
                let class = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(overlay_proc),
                    hInstance: module.into(),
                    hCursor: cursor,
                    lpszClassName: CLASS_NAME,
                    ..Default::default()
                };
                RegisterClassExW(&class);
            });
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                CLASS_NAME,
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
            .ok()?;
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            let raw = hwnd.0 as isize;
            OVERLAY.with(|ui| ui.borrow_mut().hwnd = raw);
            OVERLAY_HWND.store(raw, Ordering::Relaxed);
            Some(hwnd)
        }
    }

    fn dpi_at_region(region: Region) -> i32 {
        let rect = RECT {
            left: region.x,
            top: region.y,
            right: region.x + region.w.max(1),
            bottom: region.y + region.h.max(1),
        };
        let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
        unsafe {
            let mon = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
            let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        }
        dpi_x.max(96) as i32
    }

    fn patch_rect(patch: &Patch) -> RECT {
        RECT {
            left: patch.x,
            top: patch.y,
            right: patch.x + patch.w,
            bottom: patch.y + patch.h,
        }
    }

    unsafe fn present_overlay(hwnd: HWND) {
        let (width, height) = OVERLAY.with(|ui| {
            let s = ui.borrow().size;
            (s.cx, s.cy)
        });
        let Some(surface) = (unsafe { DibSurface::new(width, height) }) else {
            return;
        };
        let rendered = OVERLAY.with(|ui| {
            let mut ui = ui.borrow_mut();
            let ui = &mut *ui;
            let renderer = ui.renderer.get_or_insert_with(|| {
                DWriteRenderer::new().expect("DirectWrite/Direct2D unavailable")
            });
            let ok = renderer.render_to_dc(
                surface.hdc,
                ui.size.cx,
                ui.size.cy,
                &ui.patches,
                ui.selection,
            );
            (ok, ui.origin, ui.size)
        });
        let (ok, origin, size) = rendered;
        if !ok {
            return;
        }
        let _ = unsafe { GdiFlush() };
        let src_pt = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&origin),
                Some(&size),
                Some(surface.hdc),
                Some(&src_pt),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        };
    }

    fn message_point(lparam: LPARAM) -> POINT {
        POINT {
            x: lparam.0 as i16 as i32,
            y: (lparam.0 >> 16) as i16 as i32,
        }
    }

    fn patch_at(patches: &[Patch], point: POINT) -> Option<usize> {
        patches.iter().rposition(|patch| {
            !patch.rendered.is_empty() && unsafe { PtInRect(&patch_rect(patch), point).as_bool() }
        })
    }

    fn nearest_patch(patches: &[Patch], point: POINT) -> Option<usize> {
        patches
            .iter()
            .enumerate()
            .filter(|(_, patch)| !patch.rendered.is_empty())
            .min_by_key(|(_, patch)| {
                let area = patch_rect(patch);
                let dx = i64::from((area.left - point.x).max(point.x - area.right).max(0));
                let dy = i64::from((area.top - point.y).max(point.y - area.bottom).max(0));
                dx * dx + dy * dy
            })
            .map(|(index, _)| index)
    }

    fn byte_at_utf16(text: &str, target: usize) -> usize {
        use unicode_segmentation::UnicodeSegmentation;
        let mut units = 0;
        for (byte, cluster) in text.grapheme_indices(true) {
            let len = cluster.encode_utf16().count();
            if target < units + len {
                return if (target - units) * 2 < len {
                    byte
                } else {
                    byte + cluster.len()
                };
            }
            units += len;
        }
        text.len()
    }

    unsafe fn text_position(_hwnd: HWND, point: POINT, dragging: bool) -> Option<TextPosition> {
        OVERLAY.with(|ui| {
            let mut ui = ui.borrow_mut();
            let ui = &mut *ui;
            let index = patch_at(&ui.patches, point).or_else(|| {
                dragging
                    .then(|| nearest_patch(&ui.patches, point))
                    .flatten()
            })?;
            let patch = &ui.patches[index];
            let renderer = ui.renderer.get_or_insert_with(|| {
                DWriteRenderer::new().expect("DirectWrite/Direct2D unavailable")
            });
            let utf16_pos = renderer.hit_test(
                patch,
                (point.x - patch.x) as f32,
                (point.y - patch.y) as f32,
            )?;
            let offset = byte_at_utf16(&patch.rendered, utf16_pos);
            Some(TextPosition {
                patch: index,
                offset,
            })
        })
    }

    fn set_selection(hwnd: HWND, selection: Option<Selection>) {
        let changed = OVERLAY.with(|ui| {
            let mut ui = ui.borrow_mut();
            if ui.selection == selection {
                return false;
            }
            let previous = std::mem::replace(&mut ui.selection, selection);
            ui.patches.iter().enumerate().any(|(index, patch)| {
                let span = |value: Option<Selection>| {
                    value.map_or(0..0, |s| s.span(index, patch.rendered.len()))
                };
                let (before, after) = (span(previous), span(selection));
                before != after && !(before.is_empty() && after.is_empty())
            })
        });
        if changed {
            unsafe { present_overlay(hwnd) };
        }
    }

    unsafe fn extend_selection(hwnd: HWND, point: POINT) {
        let anchor = OVERLAY.with(|ui| {
            let ui = ui.borrow();
            match ui.selection {
                Some(Selection::Range { anchor, .. }) if ui.dragging => Some(anchor),
                _ => None,
            }
        });
        if let Some(anchor) = anchor
            && let Some(head) = unsafe { text_position(hwnd, point, true) }
        {
            set_selection(hwnd, Some(Selection::Range { anchor, head }));
        }
    }

    pub(crate) fn selected_text() -> Option<String> {
        OVERLAY.with(|ui| {
            let ui = ui.borrow();
            if ui.peeking || ui.minimized {
                return None;
            }
            ui.selection?.text(&ui.patches)
        })
    }

    fn copy_selection() {
        if let Some(text) = selected_text() {
            super::super::copy_overlay_selection(text);
        }
    }

    unsafe extern "system" fn overlay_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCHITTEST => unsafe {
                let mut point = message_point(lparam);
                if ScreenToClient(hwnd, &mut point).as_bool()
                    && OVERLAY.with(|ui| patch_at(&ui.borrow().patches, point).is_some())
                {
                    LRESULT(HTCLIENT as isize)
                } else {
                    LRESULT(HTTRANSPARENT as isize)
                }
            },
            WM_LBUTTONDOWN => unsafe {
                if let Some(anchor) = text_position(hwnd, message_point(lparam), false) {
                    set_selection(
                        hwnd,
                        Some(Selection::Range {
                            anchor,
                            head: anchor,
                        }),
                    );
                    OVERLAY.with(|ui| ui.borrow_mut().dragging = true);
                    SetCapture(hwnd);
                }
                LRESULT(0)
            },
            WM_MOUSEMOVE => unsafe {
                extend_selection(hwnd, message_point(lparam));
                LRESULT(0)
            },
            WM_LBUTTONUP => unsafe {
                extend_selection(hwnd, message_point(lparam));
                OVERLAY.with(|ui| ui.borrow_mut().dragging = false);
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                LRESULT(0)
            },
            WM_CAPTURECHANGED | WM_CANCELMODE => unsafe {
                OVERLAY.with(|ui| ui.borrow_mut().dragging = false);
                if msg == WM_CANCELMODE && GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                LRESULT(0)
            },
            WM_KEYDOWN if unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0 => {
                match wparam.0 as u16 {
                    key if key == VK_C.0 => copy_selection(),
                    key if key == VK_A.0 => set_selection(hwnd, Some(Selection::All)),
                    _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
                }
                LRESULT(0)
            }
            WM_COPY => {
                copy_selection();
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => unsafe {
                let mut ps = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            },
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    pub(crate) fn show_patches(region: Region, mut patches: Vec<Patch>, peeking: bool) {
        // Keep identical results available in the reader without painting over the source.
        patches.retain(|patch| patch.text != patch.source.trim());
        let Some(hwnd) = (unsafe { ensure_window() }) else {
            return;
        };
        if patches.is_empty() {
            OVERLAY.with(|ui| ui.borrow_mut().peeking = peeking);
            clear_patches();
            return;
        }
        unsafe {
            let dpi = dpi_at_region(region);
            let mut renderer = OVERLAY.with(|ui| ui.borrow_mut().renderer.take()).or_else(DWriteRenderer::new);
            if let Some(ref mut renderer) = renderer {
                for patch in &mut patches {
                    renderer.fit_patch(patch, dpi);
                }
                let clamped = patch::resolve_overlaps(&mut patches);
                for idx in clamped {
                    let patch = &mut patches[idx];
                    patch.max_w = patch.w;
                    patch.max_h = patch.h;
                    patch.max_wide_h = None;
                    renderer.fit_patch(patch, dpi);
                }
            } else {
                patch::resolve_overlaps(&mut patches);
            }

            let width = patches
                .iter()
                .map(|p| p.x + p.w)
                .max()
                .unwrap_or(0)
                .max(region.w)
                .max(1);
            let height = patches
                .iter()
                .map(|p| p.y + p.h)
                .max()
                .unwrap_or(0)
                .max(region.h)
                .max(1);
            let accessible_text = patches
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let _ = SetWindowTextW(hwnd, PCWSTR(wide_z(&accessible_text).as_ptr()));

            let (show, stop_dragging) = OVERLAY.with(|ui| {
                let mut ui = ui.borrow_mut();
                ui.selection = ui.selection.and_then(|s| s.remap(&ui.patches, &patches));
                let stop_dragging = ui.selection.is_none() && std::mem::take(&mut ui.dragging);
                ui.patches = patches;
                ui.peeking = peeking;
                ui.origin = POINT {
                    x: region.x,
                    y: region.y,
                };
                ui.size = SIZE {
                    cx: width,
                    cy: height,
                };
                ui.renderer = renderer;
                (!ui.peeking && !ui.minimized, stop_dragging)
            });
            present_overlay(hwnd);
            let flags = if show {
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW
            } else {
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE
            };
            let frame = HWND(frame_hwnd() as *mut c_void);
            let above = if frame.is_invalid() {
                below_hud()
            } else {
                frame
            };
            let _ = SetWindowPos(hwnd, Some(above), 0, 0, 0, 0, flags);
            if (stop_dragging || !show) && GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            if !show {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    pub(crate) fn clear_patches() {
        let raw = OVERLAY.with(|ui| {
            let mut ui = ui.borrow_mut();
            ui.patches.clear();
            ui.selection = None;
            ui.dragging = false;
            ui.hwnd
        });
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            unsafe {
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    fn refresh_visibility() {
        let (raw, should_show) = OVERLAY.with(|ui| {
            let mut ui = ui.borrow_mut();
            let show = !ui.patches.is_empty() && !ui.peeking && !ui.minimized;
            if !show {
                ui.dragging = false;
            }
            (ui.hwnd, show)
        });
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            unsafe {
                if !should_show && GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                let _ = ShowWindow(
                    hwnd,
                    if should_show {
                        SW_SHOWNOACTIVATE
                    } else {
                        SW_HIDE
                    },
                );
            }
        }
    }

    pub(crate) fn set_peeking(peeking: bool) {
        OVERLAY.with(|ui| ui.borrow_mut().peeking = peeking);
        refresh_visibility();
    }

    pub(crate) fn set_minimized(minimized: bool) {
        let changed = OVERLAY.with(|ui| {
            let mut ui = ui.borrow_mut();
            std::mem::replace(&mut ui.minimized, minimized) != minimized
        });
        if changed {
            refresh_visibility();
            apply_frame();
        }
    }

    pub(crate) fn move_to(x: i32, y: i32) {
        let raw = OVERLAY.with(|ui| {
            let mut ui = ui.borrow_mut();
            if let Some(region) = ui.frame_region.as_mut() {
                (region.x, region.y) = (x, y);
            }
            ui.origin = POINT { x, y };
            ui.hwnd
        });
        apply_frame();
        if raw == 0 {
            return;
        }
        let hwnd = HWND(raw as *mut c_void);
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub(crate) fn close() {
        let (raw, frame) = OVERLAY.with(|ui| {
            let mut ui = ui.borrow_mut();
            ui.patches.clear();
            ui.selection = None;
            ui.dragging = false;
            ui.peeking = false;
            ui.minimized = false;
            ui.frame_region = None;
            (
                std::mem::replace(&mut ui.hwnd, 0),
                std::mem::replace(&mut ui.frame, 0),
            )
        });
        OVERLAY_HWND.store(0, Ordering::Relaxed);
        FRAME_HWND.store(0, Ordering::Relaxed);
        for raw in [raw, frame] {
            if raw != 0 {
                unsafe {
                    let _ = DestroyWindow(HWND(raw as *mut c_void));
                }
            }
        }
    }

    #[cfg(test)]
    mod tests;
}

#[cfg(not(windows))]
mod imp {
    use super::super::patch::Patch;
    use super::super::state::Region;

    pub(crate) fn hwnd() -> isize {
        0
    }

    pub(crate) fn frame_hwnd() -> isize {
        0
    }

    pub(crate) fn show_patches(_region: Region, _patches: Vec<Patch>, _peeking: bool) {}

    pub(crate) fn clear_patches() {}

    pub(crate) fn selected_text() -> Option<String> {
        None
    }

    pub(crate) fn set_peeking(_peeking: bool) {}

    pub(crate) fn set_minimized(_minimized: bool) {}

    pub(crate) fn close() {}
}

#[cfg(windows)]
pub(crate) use imp::{move_to, show_frame};
#[cfg(windows)]
pub(crate) use imp::has_unplaced_text;
#[cfg(windows)]
pub(crate) use imp::has_placed_text;
pub(crate) use imp::{
    clear_patches, close, frame_hwnd, hwnd, selected_text, set_minimized, set_peeking, show_patches,
};
