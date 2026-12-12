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
    mod tests {
        use super::*;
        use windows::Win32::Graphics::Gdi::{COLOR_HIGHLIGHT, GetSysColor};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SendMessageW,
        };

        #[test]
        fn native_overlay_selects_translation_and_releases_capture_for_peek() {
            let mut patch = Patch::status("選択する訳文です", 200);
            (patch.x, patch.y, patch.h, patch.em) = (14, 20, 44, 20.0);
            let region = Region {
                x: unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } - 1024,
                y: unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) } - 1024,
                w: 300,
                h: 120,
            };
            show_patches(region, vec![patch], false);
            let window = HWND(hwnd() as *mut c_void);
            let (start, end) = OVERLAY.with(|ui| {
                let mut ui = ui.borrow_mut();
                let ui = &mut *ui;
                let patch = &ui.patches[0];
                let renderer = ui
                    .renderer
                    .get_or_insert_with(|| DWriteRenderer::new().expect("DirectWrite renderer"));
                let width = renderer.measure_prefix_width(patch, "選択する");
                let y = patch.y + patch.h / 2;
                ((patch.x, y), (patch.x + width, y))
            });
            let pack = |x: i32, y: i32| LPARAM(x as u16 as isize | ((y as u16 as isize) << 16));
            let send =
                |message, x, y| unsafe { SendMessageW(window, message, None, Some(pack(x, y))) };
            let hit = send(WM_NCHITTEST, region.x + start.0 + 2, region.y + start.1);
            let gap = send(WM_NCHITTEST, region.x + 4, region.y + 6);
            send(WM_LBUTTONDOWN, start.0, start.1);
            send(WM_MOUSEMOVE, end.0, end.1);
            send(WM_LBUTTONUP, end.0, end.1);
            let selected = selected_text();
            set_peeking(true);
            let peeking = (selected_text(), unsafe {
                GetCapture() != window && !IsWindowVisible(window).as_bool()
            });
            close();
            assert_eq!(hit, LRESULT(HTCLIENT as isize));
            assert_eq!(gap, LRESULT(HTTRANSPARENT as isize));
            assert_eq!(selected.as_deref(), Some("選択する"));
            assert_eq!(peeking, (None, true));
        }

        #[test]
        fn native_gothic_lettering_stays_sans_at_multiple_sizes() {
            let (w, h) = (350, 68);
            let surface = unsafe { DibSurface::new(w, h) }.expect("DIB surface");
            let mut renderer = DWriteRenderer::new().expect("DirectWrite renderer");
            for font_size in [18.0, 24.0, 36.0] {
                let mut patch = Patch::status("国回日目 画面設定", w);
                patch.source = patch.text.clone();
                patch.h = h;
                patch.em = font_size;
                patch.bg = 0x00FF_FFFF;
                patch.fg = 0;
                renderer.fit_patch(&mut patch, 96);
                assert_eq!(patch.rendered, patch.text);
                assert!(renderer.render_to_dc(surface.hdc, w, h, &[patch], None));
                let pixels = unsafe { surface.as_bytes() };
                let glyphs = patch::glyphs(
                    pixels,
                    w as usize,
                    h as usize,
                    (0, 0, w, h),
                    Some("国回日目 画面設定"),
                )
                .expect("native Gothic ink");
                assert_eq!(glyphs.family, patch::FontFamily::Sans, "{font_size}px");
            }
        }

        #[test]
        fn native_picture_repair_does_not_cover_neighboring_pixels() {
            let (w, h) = (200, 42);
            let mut source = [12, 24, 40, 255].repeat((w * h) as usize);
            for row in 0..h {
                for col in 10..12 {
                    let i = ((row * w + col) * 4) as usize;
                    source[i..i + 3].copy_from_slice(&[90, 60, 40]);
                }
            }
            for row in 12..20 {
                for col in 8..14 {
                    let i = ((row * w + col) * 4) as usize;
                    source[i..i + 3].fill(255);
                }
            }
            let mut patch = Patch::status("Save", 180);
            (patch.x, patch.y, patch.h, patch.em) = (4, 4, 30, 15.0);
            patch.align = patch::TextAlign::Right;
            patch.fg = 0x00FF_FFFF;
            patch.keep_picture(&source, w as usize, h as usize);
            let mut renderer = DWriteRenderer::new().expect("DirectWrite renderer");
            renderer.fit_patch(&mut patch, 96);
            assert_eq!(patch.rendered, patch.text);

            let surface = unsafe { DibSurface::new(w, h) }.expect("DIB surface");
            assert!(renderer.render_to_dc(surface.hdc, w, h, &[patch], None));
            let pixels = unsafe { surface.as_bytes() };
            let at = |x, y| {
                let i = ((y * w + x) * 4) as usize;
                &pixels[i..i + 4]
            };
            assert_eq!(at(10, 16), [90, 60, 40, 255]);
            assert_eq!(at(10, 11), [0, 0, 0, 0]);
            assert_eq!(at(14, 16), [0, 0, 0, 0]);
        }

        #[test]
        fn dwrite_keeps_the_complete_translation_when_it_shrinks_text() {
            let (width, height) = (470, 196);
            let mut label = Patch::status("プロジェクトロードマップを開く", 100);
            label.source_bounds = Some([18, 18, 118, 44]);
            let mut paragraph = Patch::status(
                "ファイルを保存してください。変更内容は次に開いたときに表示されます。",
                230,
            );
            let mut crowded = Patch::status("変更内容を保存する", 76);
            let mut too_narrow = Patch::status("安全に表示できない訳文", 2);
            for (p, y, h, max_w, max_h, one_line) in [
                (&mut label, 18, 26, 418, 26, true),
                (&mut paragraph, 60, 26, 230, 92, false),
                (&mut crowded, 154, 26, 76, 26, true),
                (&mut too_narrow, 182, 14, 2, 14, true),
            ] {
                (p.x, p.y, p.h, p.max_w, p.max_h) = (18, y, h, max_w, max_h);
                (p.em, p.one_line, p.bg, p.fg) = (20.0, one_line, 0x00F2EBDE, 0x00201C18);
            }
            let mut patches = [label, paragraph, crowded, too_narrow];

            let mut renderer = DWriteRenderer::new().expect("DirectWrite/Direct2D renderer");
            for patch in &mut patches {
                renderer.fit_patch(patch, 96);
            }
            let surface = unsafe { DibSurface::new(width, height) }.expect("DIB surface");
            assert!(renderer.render_to_dc(
                surface.hdc,
                width,
                height,
                &patches,
                Some(Selection::Range {
                    anchor: TextPosition {
                        patch: 0,
                        offset: 0,
                    },
                    head: TextPosition {
                        patch: 0,
                        offset: "プロ".len(),
                    },
                }),
            ));
            let pixels = unsafe { surface.as_bytes() }.to_vec();

            assert_eq!(patches[0].font_size, 20.0);
            assert_eq!(patches[0].rendered, patches[0].text);
            assert_eq!(patches[1].font_size, 20.0);
            assert!(patches[1].rendered.contains('\n'));
            assert_eq!(patches[2].rendered.replace('\n', ""), patches[2].text);
            assert!((9.0..20.0).contains(&patches[2].font_size));
            assert_eq!(patches[2].h, 26);
            assert!(patches[3].rendered.is_empty());

            // Outside all patches (e.g. (0, 0)), ULW_ALPHA target stays fully transparent.
            assert_eq!(&pixels[0..4], &[0, 0, 0, 0]);
            let refused = ((patches[3].y * width + patches[3].x) * 4) as usize;
            assert_eq!(&pixels[refused..refused + 4], &[0, 0, 0, 0]);
            // Growing the text into free space must not paint a wider background.
            assert!(patches[0].x + patches[0].w > 119);
            let next_to_source = ((patches[0].y * width + 119) * 4) as usize;
            assert_eq!(&pixels[next_to_source..next_to_source + 4], &[0, 0, 0, 0]);

            let [r, g, b, _] = unsafe { GetSysColor(COLOR_HIGHLIGHT) }.to_le_bytes();
            assert!(
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[..3] == [b, g, r] && pixel[3] == 255)
            );
            for p in &patches[..3] {
                // Inside patch rect is opaque.
                let corner = ((p.y * width + p.x) * 4) as usize;
                assert_eq!(pixels[corner + 3], 255);
                assert!(
                    (p.y..p.y + p.h).any(|y| {
                        let row = ((y * width + p.x) * 4) as usize;
                        pixels[row..row + p.w as usize * 4]
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .any(|bgra| bgra[..3].iter().all(|&channel| channel < 128))
                    }),
                    "The DirectWrite renderer painted no text for {:?}",
                    p.rendered
                );
            }
        }
    }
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
