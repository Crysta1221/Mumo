//! Owned 32-bit GDI drawing surface for the native snapshot windows.

#[cfg(test)]
use windows::Win32::Graphics::Gdi::GdiFlush;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SelectObject,
};

pub(super) struct DibSurface {
    pub(super) hdc: HDC,
    bitmap: HBITMAP,
    prev: HGDIOBJ,
    bits: *mut u32,
    width: i32,
    height: i32,
}

impl DibSurface {
    pub(super) unsafe fn new(width: i32, height: i32) -> Option<Self> {
        let (width, height) = (width.max(1), height.max(1));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let screen = unsafe { GetDC(None) };
        let hdc = unsafe { CreateCompatibleDC((!screen.is_invalid()).then_some(screen)) };
        if !screen.is_invalid() {
            unsafe {
                let _ = ReleaseDC(None, screen);
            }
        }
        if hdc.is_invalid() {
            return None;
        }
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) =
            (unsafe { CreateDIBSection(Some(hdc), &info, DIB_RGB_COLORS, &mut bits, None, 0) })
        else {
            unsafe {
                let _ = DeleteDC(hdc);
            }
            return None;
        };
        let prev = unsafe { SelectObject(hdc, bitmap.into()) };
        Some(Self {
            hdc,
            bitmap,
            prev,
            bits: bits.cast(),
            width,
            height,
        })
    }

    pub(super) fn pixels_mut(&mut self) -> &mut [u32] {
        // Only the preview writes pixels directly. Its DC is used as a read-only source.
        unsafe {
            std::slice::from_raw_parts_mut(self.bits, self.width as usize * self.height as usize)
        }
    }

    #[cfg(test)]
    pub(super) unsafe fn as_bytes(&self) -> &[u8] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(
                self.bits.cast(),
                self.width as usize * self.height as usize * 4,
            )
        }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        unsafe {
            let _ = SelectObject(self.hdc, self.prev);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.hdc);
        }
    }
}

