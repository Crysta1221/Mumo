//! Snapshot patch data and entry points for pixel sampling and layout.

use std::sync::Arc;
#[cfg(windows)]
use std::sync::OnceLock;

use super::ocr::Block;

mod glyphs;
mod layout;

use glyphs::{FAINT_GLYPH_DISTANCE, GLYPH_DISTANCE, distance, paint_out_letters, pixel};
#[cfg(any(windows, test))]
pub(crate) use glyphs::{glyphs, split_at_gaps};
pub(crate) use layout::limit_growth_to_neighbors;
#[cfg(any(windows, test))]
pub(crate) use layout::{TextLayout, fit_patch, resolve_overlaps, wrap_lines_with};

pub(super) fn plain_translation(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains("<b>") || text.contains("</b>") {
        layout::parse_inline_bold(text).0.into()
    } else {
        text.into()
    }
}

const MARGIN: i32 = 2;
#[cfg(test)]
const STATUS_BG: u32 = 0x00201C1C;
#[cfg(test)]
const STATUS_FG: u32 = 0x00F5F5F5;

/// Overlay pixels of exactly this BGR COLORREF value are transparent.
pub(crate) const KEY_COLOR: u32 = 0x00FF00FF;

/// Coarse font family detected from source glyph metrics so overlaid text preserves
/// sans-serif, serif, or monospaced document hierarchy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum FontFamily {
    #[default]
    Sans,
    Serif,
    Mono,
}

/// Horizontal text alignment detected across lines or inferred within a container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Ink metrics and colors extracted from one detected text line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Glyphs {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) w: i32,
    pub(crate) h: i32,
    /// Height of the glyph cores themselves (smaller than `h` when surrounded by a glow or outline).
    pub(crate) letters: i32,
    /// Background color in `[B, G, R]`.
    pub(crate) bg: [i32; 3],
    /// Foreground color in `[B, G, R]`.
    pub(crate) fg: [i32; 3],
    /// Median horizontal ink run width across rows (proxy for stroke weight).
    pub(crate) stem: usize,
    /// Detected coarse font family (`Sans`, `Serif`, or `Mono`).
    pub(crate) family: FontFamily,
    /// True when the glyphs lean measurably forward (italic/oblique).
    pub(crate) italic: bool,
    /// True when a leading icon before the text was trimmed from this box.
    pub(crate) icon: bool,
    /// True when the text sits over a textured photo/gradient/video rather than a flat fill.
    pub(crate) picture: bool,
}

/// Premultiplied BGRA repairs to source ink. The surrounding picture stays transparent.
/// An empty buffer means the source ink could not be removed reliably.
#[derive(Debug, PartialEq)]
pub(crate) struct Backdrop {
    pub(crate) w: i32,
    pub(crate) h: i32,
    pub(crate) bgra: Vec<u8>,
}

#[cfg(windows)]
#[derive(Debug)]
pub(crate) struct SourceInk {
    pub(crate) width: i32,
    pub(crate) height: i32,
    /// A font index in the overlay renderer and its estimated size in capture pixels.
    /// Shared by the original patch and the clones used for streaming updates.
    pub(crate) font_match: OnceLock<(usize, f32)>,
}

#[cfg(windows)]
impl PartialEq for SourceInk {
    fn eq(&self, other: &Self) -> bool {
        (self.width, self.height) == (other.width, other.height)
    }
}

/// Translation patch to render onto the screen overlay.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Patch {
    pub(crate) x: i32,
    pub(crate) min_x: i32,
    pub(crate) y: i32,
    pub(crate) w: i32,
    pub(crate) max_w: i32,
    pub(crate) max_h: i32,
    pub(crate) max_wide_h: Option<i32>,
    pub(crate) one_line: bool,
    pub(crate) h: i32,
    pub(crate) em: f32,
    pub(crate) bg: u32,
    pub(crate) fg: u32,
    pub(crate) weight: u16,
    pub(crate) family: FontFamily,
    pub(crate) italic: bool,
    pub(crate) align: TextAlign,
    /// Original ink bounds in capture pixels, independent of the translated layout.
    #[cfg(any(windows, test))]
    pub(crate) source_bounds: Option<[i32; 4]>,
    #[cfg(windows)]
    pub(crate) source_line_spacing: Option<f32>,
    #[cfg(windows)]
    pub(crate) line_spacing: Option<f32>,
    pub(crate) backdrop: Option<Arc<Backdrop>>,
    pub(crate) text: String,
    pub(crate) source: String,
    #[cfg(windows)]
    pub(crate) source_ink: Option<Arc<SourceInk>>,
    #[cfg(windows)]
    pub(crate) font_index: usize,
    pub(crate) font_size: f32,
    pub(crate) text_h: i32,
    pub(crate) rendered: String,
    /// UTF-16 `(start, length)` ranges inside `rendered` that should render bold (`<b>...</b>`).
    pub(crate) bold_ranges: Vec<(u32, u32)>,
}

impl Patch {
    pub(crate) fn new(
        bgra: &[u8],
        width: usize,
        height: usize,
        block: &Block,
        text: String,
    ) -> Self {
        let g = &block.glyphs;
        let x = (g.x - MARGIN).max(0);
        let y = (g.y - MARGIN).max(0);
        let w = (g.x + g.w + MARGIN).min(width as i32) - x;
        let h = (g.y + g.h + MARGIN).min(height as i32) - y;

        let blank_distance = (distance(g.fg, g.bg) / 2).clamp(FAINT_GLYPH_DISTANCE, GLYPH_DISTANCE);
        let blank = |col, row| distance(pixel(bgra, width, col, row), g.bg) <= blank_distance;
        let right = (x + w) as usize;
        let bottom = (y + h) as usize;
        let free_right = (right..width)
            .find(|&col| (y as usize..bottom).any(|row| !blank(col, row)))
            .unwrap_or(width) as i32;
        let right_room = (free_right - MARGIN - (x + w)).max(0);
        let free_left = (0..x as usize)
            .rev()
            .find(|&col| (y as usize..bottom).any(|row| !blank(col, row)))
            .map_or(0, |c| c + 1) as i32;
        let left_room = if g.picture {
            0
        } else {
            (x - (free_left + MARGIN)).max(0)
        };
        let (min_x, max_w) = match block.align {
            TextAlign::Left => {
                let grow = if block.lines == 1 {
                    right_room
                } else {
                    right_room.min(w / 2)
                };
                (x, w + grow)
            }
            TextAlign::Right => {
                let grow = if block.lines == 1 {
                    left_room
                } else {
                    left_room.min(w / 2)
                };
                (x - grow, w + grow)
            }
            TextAlign::Center => {
                let sym = left_room.min(right_room);
                let grow = if block.lines == 1 {
                    sym
                } else {
                    sym.min(w / 4)
                };
                (x - grow, w + grow * 2)
            }
        };

        // A taller rectangle must stay clear across its entire width, including the corner
        // that was outside both the original line and the original column.
        let clear_bottom = |left: usize, right: usize, limit| {
            (bottom..limit)
                .find(|&row| (left..right).any(|col| !blank(col, row)))
                .unwrap_or(limit)
        };
        let below = if g.picture {
            bottom
        } else {
            clear_bottom(x as usize, right, height)
        };
        let room = |below: usize| (below as i32 - MARGIN - y).max(h);
        let max_h = room(below);
        let max_wide_h = (max_w > w).then(|| {
            let left_clear = if min_x < x {
                clear_bottom(min_x as usize, x as usize, below)
            } else {
                below
            };
            let right_clear = if min_x + max_w > right as i32 {
                clear_bottom(right, (min_x + max_w) as usize, below)
            } else {
                below
            };
            room(left_clear.min(right_clear))
        });

        let (bg, fg) = (colorref(g.bg), colorref(g.fg));
        Self {
            x,
            min_x,
            y,
            w,
            max_w,
            max_h,
            max_wide_h,
            one_line: block.lines == 1,
            h,
            em: block.em,
            bg,
            fg,
            weight: block.weight,
            family: block.family,
            italic: block.italic,
            align: block.align,
            #[cfg(any(windows, test))]
            source_bounds: Some([g.x, g.y, g.x + g.w, g.y + g.h]),
            #[cfg(windows)]
            source_line_spacing: block.line_spacing,
            #[cfg(windows)]
            line_spacing: None,
            backdrop: None,
            text,
            source: block.text.clone(),
            #[cfg(windows)]
            source_ink: (block.lines == 1
                && !g.picture
                && !g.icon
                && g.letters >= 8
                && (4..=64).contains(&block.text.chars().take(65).count()))
            .then(|| {
                Arc::new(SourceInk {
                    width: g.w,
                    height: g.letters,
                    font_match: OnceLock::new(),
                })
            }),
            #[cfg(windows)]
            font_index: 0,
            font_size: 0.0,
            text_h: 0,
            rendered: String::new(),
            bold_ranges: Vec::new(),
        }
    }

    #[cfg(any(windows, test))]
    pub(crate) fn source_inset(&self) -> (i32, i32) {
        self.source_bounds.map_or((0, 0), |[left, top, _, _]| {
            let x = if self.align == TextAlign::Left {
                (left - self.x).max(0)
            } else {
                0
            };
            (x, (top - self.y).max(0))
        })
    }

    pub(crate) fn keep_picture(&mut self, bgra: &[u8], width: usize, height: usize) {
        // Keep picture repairs at their original pixel coordinates.
        self.min_x = self.x;
        self.max_w = self.w;
        self.max_h = self.h;
        self.max_wide_h = None;
        let area = (
            self.x.max(0) as usize,
            self.y.max(0) as usize,
            self.w.max(0) as usize,
            self.h.max(0) as usize,
        );
        let fg = [
            (self.fg >> 16 & 0xFF) as i32,
            (self.fg >> 8 & 0xFF) as i32,
            (self.fg & 0xFF) as i32,
        ];
        self.backdrop = Some(Arc::new(paint_out_letters(bgra, width, height, area, fg)));
    }

    #[cfg(any(windows, test))]
    pub(crate) fn overlaps(&self, other: &Patch) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }

    #[cfg(test)]
    pub(crate) fn status(text: &str, width: i32) -> Self {
        Self {
            x: 0,
            min_x: 0,
            y: 0,
            w: width,
            max_w: width,
            max_h: 0,
            max_wide_h: None,
            one_line: false,
            h: 0,
            em: 0.0,
            bg: STATUS_BG,
            fg: STATUS_FG,
            weight: 400,
            family: FontFamily::Sans,
            italic: false,
            align: TextAlign::Left,
            #[cfg(any(windows, test))]
            source_bounds: None,
            #[cfg(windows)]
            source_line_spacing: None,
            #[cfg(windows)]
            line_spacing: None,
            backdrop: None,
            text: text.to_string(),
            source: String::new(),
            #[cfg(windows)]
            source_ink: None,
            #[cfg(windows)]
            font_index: 0,
            font_size: 0.0,
            text_h: 0,
            rendered: String::new(),
            bold_ranges: Vec::new(),
        }
    }
}

pub(crate) fn colorref([b, g, r]: [i32; 3]) -> u32 {
    let color = (b as u32) << 16 | (g as u32) << 8 | r as u32;
    if color == KEY_COLOR {
        color ^ 0x010000
    } else {
        color
    }
}

#[cfg(test)]
mod tests;
