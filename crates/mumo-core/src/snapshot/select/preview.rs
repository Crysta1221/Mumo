//! Composes the dimmer and outline into one layered window.

use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::UI::WindowsAndMessaging::{
    ULW_ALPHA, UPDATELAYEREDWINDOWINFO, UpdateLayeredWindowIndirect,
};

use super::super::surface::DibSurface;

pub(super) const DIM_PIXEL: u32 = 110 << 24;
pub(super) const DRAG_PIXEL: u32 = 0xFF3B_82F6;
const HOVER_PIXEL: u32 = 0xFFFF_FFFF;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Frame {
    cutout: RECT,
    edges: [RECT; 4],
    color: u32,
}

impl Frame {
    pub(super) fn new(rect: RECT, dpi: i32, dragging: bool) -> Self {
        let thickness = (3 * dpi / 96).max(2);
        let outset = if dragging { thickness } else { 0 };
        let left = rect.left - outset;
        let top = rect.top - outset;
        let right = rect.right + outset;
        let bottom = rect.bottom + outset;
        let inner_top = (top + thickness).min(bottom);
        let inner_bottom = (bottom - thickness).max(top);
        Self {
            cutout: if dragging { rect } else { RECT::default() },
            edges: [
                RECT {
                    left,
                    top,
                    right,
                    bottom: inner_top,
                },
                RECT {
                    left,
                    top: inner_bottom,
                    right,
                    bottom,
                },
                RECT {
                    left,
                    top: inner_top,
                    right: (left + thickness).min(right),
                    bottom: inner_bottom,
                },
                RECT {
                    left: (right - thickness).max(left),
                    top: inner_top,
                    right,
                    bottom: inner_bottom,
                },
            ],
            color: if dragging { DRAG_PIXEL } else { HOVER_PIXEL },
        }
    }
}

pub(super) struct Preview {
    surface: DibSurface,
    bounds: RECT,
    frame: Frame,
    dirty: Option<RECT>,
}

impl Preview {
    pub(super) fn new(width: i32, height: i32) -> Option<Self> {
        let mut surface = unsafe { DibSurface::new(width, height) }?;
        surface.pixels_mut().fill(DIM_PIXEL);
        let bounds = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        Some(Self {
            surface,
            bounds,
            frame: Frame::default(),
            dirty: Some(bounds),
        })
    }

    fn fill(&mut self, rect: RECT, color: u32) {
        let rect = intersection(rect, self.bounds);
        if rect.right <= rect.left || rect.bottom <= rect.top {
            return;
        }
        let stride = self.bounds.right as usize;
        let pixels = self.surface.pixels_mut();
        for y in rect.top as usize..rect.bottom as usize {
            let row = y * stride;
            pixels[row + rect.left as usize..row + rect.right as usize].fill(color);
        }
        self.dirty = Some(self.dirty.map_or(rect, |dirty| RECT {
            left: dirty.left.min(rect.left),
            top: dirty.top.min(rect.top),
            right: dirty.right.max(rect.right),
            bottom: dirty.bottom.max(rect.bottom),
        }));
    }

    pub(super) fn draw(&mut self, hwnd: HWND, frame: Frame) -> windows::core::Result<()> {
        if self.frame != frame {
            // Restore the old outline and only touch the part of the cutout that changed.
            for edge in self.frame.edges {
                self.fill(edge, DIM_PIXEL);
                self.fill(intersection(edge, frame.cutout), 0);
            }
            for rect in subtract(self.frame.cutout, frame.cutout) {
                self.fill(rect, DIM_PIXEL);
            }
            for rect in subtract(frame.cutout, self.frame.cutout) {
                self.fill(rect, 0);
            }
            for edge in frame.edges {
                self.fill(edge, frame.color);
            }
            self.frame = frame;
        }
        if let Some(dirty) = self.dirty {
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            // Present both the outline and the cutout together. Keep the damage if a
            // presentation fails so that the next input can retry with the latest frame.
            unsafe {
                UpdateLayeredWindowIndirect(
                    hwnd,
                    &UPDATELAYEREDWINDOWINFO {
                        cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                        psize: &SIZE {
                            cx: self.bounds.right,
                            cy: self.bounds.bottom,
                        },
                        hdcSrc: self.surface.hdc,
                        pptSrc: &POINT::default(),
                        pblend: &blend,
                        dwFlags: ULW_ALPHA,
                        prcDirty: &dirty,
                        ..Default::default()
                    },
                )
            }
            .ok()?;
            self.dirty = None;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn pixel(&self, x: usize, y: usize) -> u32 {
        assert!(self.dirty.is_none());
        let start = (y * self.bounds.right as usize + x) * 4;
        let pixels = unsafe { self.surface.as_bytes() };
        u32::from_le_bytes(pixels[start..start + 4].try_into().unwrap())
    }
}

fn intersection(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}

fn subtract(rect: RECT, other: RECT) -> [RECT; 4] {
    let overlap = intersection(rect, other);
    if overlap.right <= overlap.left || overlap.bottom <= overlap.top {
        return [rect, RECT::default(), RECT::default(), RECT::default()];
    }
    [
        RECT {
            bottom: overlap.top,
            ..rect
        },
        RECT {
            top: overlap.bottom,
            ..rect
        },
        RECT {
            top: overlap.top,
            right: overlap.left,
            bottom: overlap.bottom,
            ..rect
        },
        RECT {
            left: overlap.right,
            top: overlap.top,
            bottom: overlap.bottom,
            ..rect
        },
    ]
}
