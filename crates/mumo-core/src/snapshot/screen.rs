//! GDI screen capture into top-down 32-bit BGRA buffers with capture-exclusion settlement.

use super::state::Region;

/// Tightly packed top-down 32-bit BGRA pixel buffer of a captured screen region.
pub(crate) struct CapturedFrame {
    pub w: usize,
    pub h: usize,
    pub bgra: Vec<u8>,
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use windows::Win32::Graphics::Dwm::DwmFlush;

    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC,
        CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC,
        HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowDisplayAffinity, IsWindow, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    };

    use super::{CapturedFrame, Region};

    struct CaptureHandles {
        screen: HDC,
        mem: HDC,
        dib: HBITMAP,
        old: HGDIOBJ,
    }

    impl Drop for CaptureHandles {
        fn drop(&mut self) {
            unsafe {
                if !self.old.is_invalid() {
                    let _ = SelectObject(self.mem, self.old);
                }
                if !self.dib.is_invalid() {
                    let _ = DeleteObject(self.dib.into());
                }
                if !self.mem.is_invalid() {
                    let _ = DeleteDC(self.mem);
                }
                if !self.screen.is_invalid() {
                    let _ = ReleaseDC(None, self.screen);
                }
            }
        }
    }

    /// Ensures every non-zero window handle in `exclude_hwnds` is excluded from DWM/GDI capture.
    /// Returns `true` when `WDA_EXCLUDEFROMCAPTURE` was newly applied to any window.
    fn ensure_excluded_from_capture(exclude_hwnds: &[isize]) -> bool {
        let mut newly_applied = false;
        for &raw in exclude_hwnds {
            if raw == 0 {
                continue;
            }
            let hwnd = HWND(raw as *mut c_void);
            unsafe {
                if !IsWindow(Some(hwnd)).as_bool() {
                    continue;
                }
                let mut current = 0u32;
                let ok = GetWindowDisplayAffinity(hwnd, &mut current).is_ok();
                if (!ok || current != WDA_EXCLUDEFROMCAPTURE.0)
                    && SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_ok()
                {
                    newly_applied = true;
                }
            }
        }
        newly_applied
    }

    pub(crate) fn capture_region(
        region: Region,
        exclude_hwnds: &[isize],
    ) -> Result<CapturedFrame, String> {
        if region.w <= 0 || region.h <= 0 {
            return Err("選択範囲のサイズが不正です。".into());
        }

        if ensure_excluded_from_capture(exclude_hwnds) {
            // Only newly protected windows need compositor synchronization.
            unsafe { DwmFlush() }.map_err(|e| e.to_string())?;
        }

        let byte_len = (region.w as usize)
            .checked_mul(region.h as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| "選択範囲が大きすぎます。".to_string())?;

        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err("画面のDCを取得できませんでした。".into());
            }
            let mem = CreateCompatibleDC(Some(screen));
            if mem.is_invalid() {
                let _ = ReleaseDC(None, screen);
                return Err("互換DCを作成できませんでした。".into());
            }

            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: region.w,
                    biHeight: -region.h, // Negative height requests top-down rows.
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bits: *mut c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| {
                    let _ = DeleteDC(mem);
                    let _ = ReleaseDC(None, screen);
                    format!("DIBの作成に失敗しました: {e}")
                })?;
            if dib.is_invalid() || bits.is_null() {
                if !dib.is_invalid() {
                    let _ = DeleteObject(dib.into());
                }
                let _ = DeleteDC(mem);
                let _ = ReleaseDC(None, screen);
                return Err("DIBバッファの初期化に失敗しました。".into());
            }

            let old = SelectObject(mem, dib.into());
            let _handles = CaptureHandles {
                screen,
                mem,
                dib,
                old,
            };

            BitBlt(
                mem,
                0,
                0,
                region.w,
                region.h,
                Some(screen),
                region.x,
                region.y,
                SRCCOPY | CAPTUREBLT,
            )
            .map_err(|e| format!("画面キャプチャに失敗しました: {e}"))?;
            let _ = GdiFlush();

            let slice = std::slice::from_raw_parts(bits as *const u8, byte_len);
            let bgra = slice.to_vec();
            Ok(CapturedFrame {
                w: region.w as usize,
                h: region.h as usize,
                bgra,
            })
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{CapturedFrame, Region};

    pub(crate) fn capture_region(
        _region: Region,
        _exclude_hwnds: &[isize],
    ) -> Result<CapturedFrame, String> {
        Err("Snapshot screen capture is only supported on Windows.".into())
    }
}

pub(crate) use imp::capture_region;
