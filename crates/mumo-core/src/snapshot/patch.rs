//! Pixel-level glyph analysis, picture backdrop inpainting, change detection,
//! and Japanese kinsoku wrapping for overlay translation patches.

#[cfg(any(windows, test))]
use std::collections::HashMap;
use std::sync::Arc;
#[cfg(windows)]
use std::sync::OnceLock;

#[cfg(any(windows, test))]
use icu_segmenter::{LineSegmenter, options::LineBreakWordOption};
#[cfg(any(windows, test))]
use unicode_segmentation::UnicodeSegmentation;

use super::ocr::Block;

/// Overlay pixels of exactly this BGR COLORREF value are transparent.
pub(crate) const KEY_COLOR: u32 = 0x00FF00FF;

const GLYPH_DISTANCE: i32 = 64;
const FAINT_GLYPH_DISTANCE: i32 = 24;
const MARGIN: i32 = 2;
#[cfg(any(windows, test))]
const EDGE_COLUMNS: usize = 2;
const SAME_BG: i32 = 30;
#[cfg(any(windows, test))]
const FLAT_BG: i32 = 8;
const SAME_FG: i32 = 80;
const OWN_FG: i32 = 30;
const BOLD_STEM: usize = 8;
const MIN_BOLD_STEM: usize = 4;
#[allow(dead_code)]
const STATUS_BG: u32 = 0x00201C1C;
#[allow(dead_code)]
const STATUS_FG: u32 = 0x00F5F5F5;
#[cfg(any(windows, test))]
const MONOSPACED_RUNS: usize = 5;
#[cfg(any(windows, test))]
const MONOSPACED_SLACK: f32 = 0.15;
#[cfg(any(windows, test))]
const MONOSPACED_FEW: usize = 7;
#[cfg(any(windows, test))]
const MONOSPACED_STRAYS: usize = 16;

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

impl Glyphs {
    pub(crate) fn bold(&self) -> bool {
        let min_stem = (self.letters.max(0) as usize / 4).max(MIN_BOLD_STEM);
        self.stem >= min_stem
            && self.stem.saturating_sub(1) as i32 * BOLD_STEM as i32 > self.letters
    }

    pub(crate) fn weight(&self) -> u16 {
        if self.bold() {
            return 700;
        }
        let h = self.letters.max(1) as f32;
        if self.stem >= 3 && (self.stem as f32 / h) >= 0.145 {
            600
        } else {
            400
        }
    }

    pub(crate) fn same_style(&self, other: &Glyphs) -> bool {
        distance(self.bg, other.bg) <= SAME_BG && self.same_fg(other)
    }

    pub(crate) fn same_fg(&self, other: &Glyphs) -> bool {
        distance(self.fg, other.fg) <= SAME_FG
    }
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

fn distance(a: [i32; 3], b: [i32; 3]) -> i32 {
    (0..3).map(|c| (a[c] - b[c]).abs()).sum()
}

fn pixel(bgra: &[u8], width: usize, x: usize, y: usize) -> [i32; 3] {
    let p = &bgra[(y * width + x) * 4..][..3];
    [p[0] as i32, p[1] as i32, p[2] as i32]
}

#[cfg(any(windows, test))]
fn count_color(bins: &mut HashMap<u16, [u64; 4]>, [b, g, r]: [i32; 3]) {
    let bin = bins
        .entry(((b >> 3) << 10 | (g >> 3) << 5 | r >> 3) as u16)
        .or_default();
    bin[0] += 1;
    bin[1] += b as u64;
    bin[2] += g as u64;
    bin[3] += r as u64;
}

#[cfg(any(windows, test))]
fn mean_color([n, b, g, r]: [u64; 4]) -> [i32; 3] {
    [(b / n) as i32, (g / n) as i32, (r / n) as i32]
}

/// Analyzes the ink, background, stroke weight, and tight bounding box inside a detector rectangle
/// on a top-down BGRA image.
#[cfg(any(windows, test))]
pub(crate) fn glyphs(
    bgra: &[u8],
    width: usize,
    height: usize,
    (x, y, w, h): (i32, i32, i32, i32),
    text: Option<&str>,
) -> Option<Glyphs> {
    let x0 = x.clamp(0, width as i32) as usize;
    let y0 = y.clamp(0, height as i32) as usize;
    let x1 = (x + w).clamp(0, width as i32) as usize;
    let y1 = (y + h).clamp(0, height as i32) as usize;
    if x0 >= x1 || y0 >= y1 {
        return None;
    }

    // 5-bit quantized color histogram in the middle band isolates background from thin glyphs.
    let quarter = (y1 - y0) / 4;
    let middle = y0 + quarter..y1 - quarter;
    let mut bins: HashMap<u16, [u64; 4]> = HashMap::new();
    for row in middle.clone() {
        for col in x0..x1 {
            count_color(&mut bins, pixel(bgra, width, col, row));
        }
    }
    let (_, &background) = bins.iter().max_by_key(|&(key, bin)| (bin[0], *key))?;
    let n = background[0];
    let mut bg = mean_color(background);

    let ends: Vec<usize> = (x0..x1)
        .take(EDGE_COLUMNS)
        .chain((x0..x1).rev().take(EDGE_COLUMNS))
        .collect();
    let around: Vec<[i32; 3]> = middle
        .clone()
        .flat_map(|row| ends.iter().map(move |&col| (col, row)))
        .map(|(col, row)| pixel(bgra, width, col, row))
        .collect();
    let sides = [
        (x0, x1, y0, y0 + 1),
        (x0, x1, y1 - 1, y1),
        (x0, (x0 + EDGE_COLUMNS).min(x1), middle.start, middle.end),
        (
            x1.saturating_sub(EDGE_COLUMNS).max(x0),
            x1,
            middle.start,
            middle.end,
        ),
    ]
    .map(|(left, right, top, bottom)| {
        let same = |limit| {
            (top..bottom)
                .map(|row| {
                    (left..right)
                        .filter(|&col| distance(pixel(bgra, width, col, row), bg) <= limit)
                        .count()
                })
                .sum::<usize>()
        };
        (
            same(SAME_BG),
            same(FLAT_BG),
            (right - left) * (bottom - top),
        )
    });
    let flat_edge = sides.iter().map(|s| s.0).sum::<usize>() * 10
        >= sides.iter().map(|s| s.2).sum::<usize>() * 9
        || sides
            .iter()
            .filter(|&&(_, flat, total)| flat * 10 >= total * 9)
            .count()
            >= 3;
    let picture = n * 2 < (middle.len() * (x1 - x0)) as u64 && !flat_edge;
    if picture {
        bg = [0, 1, 2]
            .map(|c| around.iter().map(|p| p[c]).sum::<i32>() / around.len().max(1) as i32);
    }
    let ink_distance = if flat_edge {
        FAINT_GLYPH_DISTANCE
    } else {
        GLYPH_DISTANCE
    };
    let is_ink = |col: usize, row: usize| distance(pixel(bgra, width, col, row), bg) > ink_distance;

    // Trim vertical borders/rules on flat backgrounds before finding the text band.
    let rows = y1 - y0;
    let is_rule =
        |col: usize| !picture && (y0..y1).filter(|&row| is_ink(col, row)).count() * 10 >= rows * 7;
    let mut cols: Vec<usize> = (x0..x1).filter(|&col| !is_rule(col)).collect();

    let band = |cols: &[usize]| {
        let (mut found, mut best, mut run_top, mut blank) = (None, i32::MIN, None, 0);
        for row in y0..=y1 {
            if row < y1 && cols.iter().filter(|&&col| is_ink(col, row)).take(3).count() == 3 {
                run_top.get_or_insert(row);
                blank = 0;
                continue;
            }
            blank += 1;
            if let Some(start) = run_top.filter(|_| blank > 1 || row == y1) {
                let end = row + 1 - blank;
                let in_middle = end.min(middle.end) as i32 - start.max(middle.start) as i32;
                if in_middle > best {
                    (found, best) = (Some((start, end)), in_middle);
                }
                run_top = None;
            }
        }
        found
    };
    let (mut top, mut bottom) = band(&cols)?;

    // Trim leading UI icons unless the line is monospaced text with wide word spacing.
    let first = text.and_then(|t| t.split(' ').next()).unwrap_or("");
    let first = first.split_inclusive('.').next().unwrap_or(first);
    let mut icon = false;
    let stretches = runs(
        cols.iter()
            .filter(|&&col| (top..bottom).any(|row| is_ink(col, row)))
            .map(|&col| col as i32),
    );
    let monospaced = text.is_some_and(|t| {
        fixed_pitch(&stretches, (bottom - top) as i32, t.chars().count()).is_some()
    });
    while text.is_some() && !monospaced {
        let inked: Vec<usize> = cols
            .iter()
            .copied()
            .filter(|&col| (top..bottom).any(|row| is_ink(col, row)))
            .collect();
        let tall = bottom - top;
        let letters: usize = first
            .chars()
            .map(|c| {
                if matches!(c, '\u{AC00}'..='\u{D7A3}') {
                    2
                } else {
                    1
                }
            })
            .sum();
        let word_w = letters * tall * 9 / 20;
        let is_word = |w: usize| {
            first
                .trim_end_matches('.')
                .chars()
                .all(char::is_alphanumeric)
                && w * 2 >= word_w
                && w * 10 <= word_w * 17
        };
        let gap = inked
            .windows(2)
            .position(|pair| (pair[1] - pair[0]) * 5 > tall * 3);
        let Some(i) = gap.filter(|&i| {
            (inked[i] - inked[0]) * 2 <= tall * 3 && !is_word(inked[i] - inked[0] + 1)
        }) else {
            break;
        };
        cols.retain(|&col| col > inked[i]);
        (top, bottom) = band(&cols)?;
        icon = true;
    }

    // Extend vertically for lone ascenders/descenders (<3 px wide).
    let reach = (bottom - top) / 2;
    for _ in 0..reach {
        if top > y0 && cols.iter().any(|&col| is_ink(col, top - 1)) {
            top -= 1;
        }
        if bottom < y1 && cols.iter().any(|&col| is_ink(col, bottom)) {
            bottom += 1;
        }
    }

    // Re-attach sparse above/below diacritics (such as Thai vowels) separated by a small blank gap.
    let row_ink = |row: usize| cols.iter().filter(|&&col| is_ink(col, row)).count();
    let tall = bottom - top;
    let peak = (top..bottom).map(row_ink).max().unwrap_or(0);
    let gap = tall / 6 + 2;
    let marks = |rows: std::ops::Range<usize>| {
        rows.len() * 3 <= tall && rows.clone().all(|row| row_ink(row) * 4 <= peak)
    };
    if let Some(start) = (bottom..(bottom + gap).min(y1)).find(|&row| row_ink(row) > 0)
        && let Some(end) = (start..y1).find(|&row| row_ink(row) == 0)
    {
        let beyond = (end..y1)
            .find(|&row| row_ink(row) > 0)
            .map_or(usize::MAX, |row| row - end);
        if marks(start..end) && beyond >= start - bottom {
            bottom = end;
        }
    }
    if let Some(end) = (top.saturating_sub(gap).max(y0)..top)
        .rev()
        .find(|&row| row_ink(row) > 0)
        .map(|row| row + 1)
        && let Some(start) = (y0..end)
            .rev()
            .find(|&row| row_ink(row) == 0)
            .map(|row| row + 1)
    {
        let beyond = (y0..start)
            .rev()
            .find(|&row| row_ink(row) > 0)
            .map_or(usize::MAX, |row| start - 1 - row);
        if marks(start..end) && beyond >= top - end {
            top = start;
        }
    }

    // Split adjacent lines bridged by a single descender at their thin seam row.
    let ink: Vec<usize> = (top..bottom)
        .map(|row| cols.iter().filter(|&&col| is_ink(col, row)).count())
        .collect();
    let peak = *ink.iter().max()?;
    let solid = |n: &usize| n * 2 >= peak;
    let (first_solid, last_solid) = (
        top + ink.iter().position(solid)?,
        top + ink.iter().rposition(solid)?,
    );
    let centre = (middle.start + middle.end) / 2;
    let base = top;
    for row in (first_solid..last_solid).filter(|&row| ink[row - base] * 8 < peak) {
        if row < centre {
            top = row + 1;
        } else {
            bottom = row;
            break;
        }
    }

    if top >= bottom {
        return None;
    }

    let (mut left, mut right) = (x1, x0);
    let (mut fg, mut farthest) = (bg, 0);
    bins.clear();
    let mut run_hist = [0u32; 32];
    for row in top..bottom {
        let mut run = 0;
        for &col in &cols {
            let p = pixel(bgra, width, col, row);
            let far = distance(p, bg);
            if far > ink_distance {
                (left, right) = (left.min(col), right.max(col));
                run += 1;
                if middle.contains(&row) {
                    count_color(&mut bins, p);
                    if far > farthest {
                        (fg, farthest) = (p, far);
                    }
                }
            } else if run > 0 {
                run_hist[run.min(31)] += 1;
                run = 0;
            }
        }
    }
    if right < left {
        return None;
    }
    // Color fringing from subpixel antialiasing can produce isolated extremes. Sample
    // a recurring stroke color toward the high-contrast end of the ink histogram.
    if let Some(support) = bins.values().map(|bin| bin[0]).max() {
        fg = bins
            .into_values()
            .filter(|bin| bin[0] >= (support / 16).max(2))
            .map(|bin| (mean_color(bin), bin[0]))
            .max_by_key(|&(color, count)| (distance(color, bg), count, color))
            .map_or(fg, |(color, _)| color);
    }

    let h = (bottom - top) as i32;
    let letter = |col: usize, row: usize| is_letter(pixel(bgra, width, col, row), fg, bg, picture);
    let counts: Vec<usize> = (top..bottom)
        .map(|row| cols.iter().filter(|&&col| letter(col, row)).count())
        .collect();
    let mut bands: Vec<(usize, usize)> = Vec::new();
    for (i, _) in counts.iter().enumerate().filter(|(_, n)| **n > 0) {
        match bands.last_mut() {
            Some(run) if run.1 == i => run.1 += 1,
            _ => bands.push((i, i + 1)),
        }
    }
    let densest = counts
        .iter()
        .enumerate()
        .max_by_key(|(_, n)| **n)
        .map_or(0, |(i, _)| i);
    let letters = match bands.iter().position(|r| r.0 <= densest && densest < r.1) {
        Some(main) => {
            let apart = |(start, end): (usize, usize), gap: usize| {
                (end - start) * 2 < gap || top + start == y0 || top + end == y1
            };
            let (mut a, mut b) = (main, main);
            while a > 0 && !apart(bands[a - 1], bands[a].0 - bands[a - 1].1) {
                a -= 1;
            }
            while b + 1 < bands.len() && !apart(bands[b + 1], bands[b + 1].0 - bands[b].1) {
                b += 1;
            }
            (bands[b].1 - bands[a].0) as i32
        }
        None => 0,
    };
    let glow = letters > 0 && (letters * 8 < h * 7 || picture && letters < h);
    if glow && (picture || h - letters > 2) {
        run_hist = [0; 32];
        for row in top..bottom {
            let mut run = 0;
            for &col in &cols {
                if letter(col, row) {
                    run += 1;
                } else if run > 0 {
                    run_hist[run.min(31)] += 1;
                    run = 0;
                }
            }
        }
    }
    let half = run_hist.iter().sum::<u32>() / 2;
    let mut seen = 0;
    let stem = run_hist
        .iter()
        .position(|&n| {
            seen += n;
            seen > half
        })
        .unwrap_or(0);
    let letter_stretches = runs(
        (left..=right)
            .filter(|&col| (top..bottom).any(|row| letter(col, row)))
            .map(|col| col as i32),
    );
    let core_letters = if glow { letters } else { h };
    let is_mono = text.is_some_and(|t| {
        // Fullwidth CJK glyphs also have regular advances in proportional families.
        !t.chars().any(|c| c.is_alphabetic() && super::ocr::is_cjk(c))
            && fixed_pitch(&letter_stretches, core_letters, t.chars().count()).is_some()
    });
    let (serif, italic) = if !picture && !icon && core_letters >= 12 {
        (
            !is_mono
                && detect_serif(
                    &letter,
                    (top, bottom),
                    core_letters,
                    stem,
                    &letter_stretches,
                ),
            detect_italic(&letter, (top, bottom), core_letters, &letter_stretches),
        )
    } else {
        (false, false)
    };
    let family = if is_mono {
        FontFamily::Mono
    } else if serif {
        FontFamily::Serif
    } else {
        FontFamily::Sans
    };
    let (x, y) = (left as i32, top as i32);
    Some(Glyphs {
        x,
        y,
        w: right as i32 + 1 - x,
        h,
        letters: core_letters,
        bg,
        fg,
        stem,
        family,
        italic,
        icon,
        picture,
    })
}

/// Require short terminals on both ends of a stem in several separate glyphs.
/// A crossbar or the edge of a box is common in sans-serif lettering.
#[cfg(any(windows, test))]
fn detect_serif(
    letter: &impl Fn(usize, usize) -> bool,
    (y0, y1): (usize, usize),
    letters: i32,
    stem: usize,
    stretches: &[(i32, i32)],
) -> bool {
    if letters < 14 || stem < 2 || stretches.len() < 4 || y1.saturating_sub(y0) < 10 {
        return false;
    }
    let bh = y1 - y0;
    let body_top = y0 + bh / 4;
    let body_bot = y1 - bh / 4;
    let inset = (bh / 5).clamp(2, 5);
    if body_bot <= body_top {
        return false;
    }
    let max_wing = stem.clamp(2, bh / 3);
    let serifs = stretches
        .iter()
        .filter(|&&(start, end)| {
            let glyph = start as usize..end as usize;
            let extent = |col, row| {
                let left = (glyph.start..col).rev().take_while(|&c| letter(c, row));
                let right = (col + 1..glyph.end).take_while(|&c| letter(c, row));
                (left.count(), right.count())
            };
            glyph.clone().any(|col| {
                let stem_rows = (body_top..body_bot).filter(|&r| letter(col, r)).count();
                if stem_rows * 4 < (body_bot - body_top) * 3 {
                    return false;
                }
                let terminal = |end_row, inner_row| {
                    if !letter(col, end_row) || !letter(col, inner_row) {
                        return false;
                    }
                    let (left, right) = extent(col, end_row);
                    let (body_left, body_right) = extent(col, inner_row);
                    left > body_left
                        && right > body_right
                        && left - body_left <= max_wing
                        && right - body_right <= max_wing
                };
                (terminal(y0, y0 + inset) || terminal(y0 + 1, y0 + inset))
                    && (terminal(y1 - 1, y1 - 1 - inset) || terminal(y1 - 2, y1 - 1 - inset))
            })
        })
        .count();
    serifs >= 3 && serifs * 2 >= stretches.len()
}

/// Estimates glyph slant from the median horizontal centroid delta between upper and lower thirds
/// across medium-width connected glyph components.
#[cfg(any(windows, test))]
fn detect_italic(
    letter: &impl Fn(usize, usize) -> bool,
    (y0, y1): (usize, usize),
    letters: i32,
    stretches: &[(i32, i32)],
) -> bool {
    let bh = y1.saturating_sub(y0);
    if letters < 12 || bh < 9 || stretches.len() < 4 {
        return false;
    }
    let band = (bh / 3).max(2);
    let top_rows = y0..y0 + band;
    let bot_rows = y1 - band..y1;
    let dy = ((y1 - band) as f32 + band as f32 * 0.5) - (y0 as f32 + band as f32 * 0.5);
    if dy < 3.0 {
        return false;
    }
    let max_run_w = (letters * 3 / 2).max(4);
    let mut shears = Vec::new();
    for &(r0, r1) in stretches {
        let rw = r1 - r0;
        if rw < 2 || rw > max_run_w {
            continue;
        }
        let centroid = |rows: std::ops::Range<usize>| -> Option<f32> {
            let (mut sum, mut cnt) = (0usize, 0usize);
            for row in rows {
                for col in r0..r1 {
                    if letter(col as usize, row) {
                        sum += col as usize;
                        cnt += 1;
                    }
                }
            }
            (cnt > 0).then(|| sum as f32 / cnt as f32)
        };
        if let (Some(cx_top), Some(cx_bot)) = (centroid(top_rows.clone()), centroid(bot_rows.clone()))
        {
            shears.push((cx_top - cx_bot) / dy);
        }
    }
    if shears.len() < 4 {
        return false;
    }
    let positive = shears.iter().filter(|&&s| s >= 0.08).count();
    shears.sort_by(f32::total_cmp);
    let median = shears[shears.len() / 2];
    median >= 0.12 && positive * 5 >= shears.len() * 3
}

#[cfg(any(windows, test))]
fn is_letter(p: [i32; 3], fg: [i32; 3], bg: [i32; 3], picture: bool) -> bool {
    distance(p, fg) < distance(p, bg) && (!picture || distance(p, fg) <= SAME_FG)
}

/// Splits a wide detector box at blank column gaps much wider than normal word spacing (such as
/// menu bars or table cells read as a single line).
#[cfg(any(windows, test))]
pub(crate) fn split_at_gaps(
    bgra: &[u8],
    width: usize,
    height: usize,
    rect: (i32, i32, i32, i32),
    text: &str,
) -> Vec<(i32, i32, i32, i32)> {
    let chars = text.chars().filter(|c| !c.is_whitespace()).count();
    let Some(g) = glyphs(bgra, width, height, rect, None).filter(|_| chars > 1) else {
        return vec![rect];
    };
    let glow = g.letters < g.h;
    let letter = |col: i32, row: i32| {
        let p = pixel(bgra, width, col as usize, row as usize);
        if glow {
            distance(p, g.fg) < distance(p, g.bg)
        } else {
            distance(p, g.bg) > GLYPH_DISTANCE
        }
    };
    let inked = |col: i32| (g.y..g.y + g.h).any(|row| letter(col, row));
    let runs = runs((g.x..g.x + g.w).filter(|&col| inked(col)));
    let gaps: Vec<(i32, i32)> = runs.windows(2).map(|r| (r[0].1, r[1].0 - r[0].1)).collect();
    let between_words: i32 = gaps
        .iter()
        .map(|&(_, w)| w)
        .filter(|&w| w * 5 >= g.letters)
        .sum();
    let letter_w = (g.w - between_words) / chars as i32;
    let cell = fixed_pitch(&runs, g.letters, text.chars().count());
    let wide = |w: i32| w * 2 >= letter_w * 3 && cell.is_none_or(|c| w as f32 >= c * 2.0);
    let mut spaces: Vec<i32> = gaps
        .iter()
        .map(|&(_, w)| w)
        .filter(|&w| w * 5 >= g.letters && !wide(w))
        .collect();
    spaces.sort_unstable();
    let usual = spaces.get(spaces.len() / 2).copied().unwrap_or(0);
    let cuts = gaps
        .iter()
        .filter(|&&(_, w)| wide(w) && w * 10 >= usual * 18)
        .map(|&(start, w)| start + w / 2);
    let (x, y, w, h) = rect;
    let edges: Vec<i32> = std::iter::once(x)
        .chain(cuts)
        .chain(std::iter::once(x + w))
        .collect();
    edges
        .windows(2)
        .map(|e| (e[0], y, e[1] - e[0], h))
        .collect()
}

#[cfg(any(windows, test))]
fn runs(cols: impl Iterator<Item = i32>) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = Vec::new();
    for col in cols {
        match out.last_mut() {
            Some(run) if run.1 == col => run.1 = col + 1,
            _ => out.push((col, col + 1)),
        }
    }
    out
}

#[cfg(any(windows, test))]
fn fixed_pitch(runs: &[(i32, i32)], tall: i32, cells: usize) -> Option<f32> {
    if runs.len() < MONOSPACED_RUNS || cells < 2 {
        return None;
    }
    let mut between_letters: Vec<i32> = runs
        .windows(2)
        .map(|r| r[1].0 - r[0].1)
        .filter(|&w| w * 5 < tall)
        .collect();
    between_letters.sort_unstable();
    let between_letters = between_letters
        .get(between_letters.len() / 2)
        .copied()
        .unwrap_or(0);
    let span = (runs[runs.len() - 1].1 - runs[0].0) as f32;
    (0..=20)
        .map(|side| span / (cells as f32 - side as f32 / 20.0))
        .find(|&cell| {
            let letters = |&(from, to): &(i32, i32)| {
                ((to - from + between_letters) as f32 / cell)
                    .round()
                    .max(1.0)
            };
            if runs.len() < MONOSPACED_FEW && runs.iter().any(|run| letters(run) > 1.0) {
                return false;
            }
            let middles: Vec<f32> = runs
                .iter()
                .map(|run| {
                    (((run.0 + run.1) as f32 - (letters(run) - 1.0) * cell) / 2.0 / cell)
                        .rem_euclid(1.0)
                })
                .collect();
            let apart = |a: f32, b: f32| (a - b).rem_euclid(1.0).min((b - a).rem_euclid(1.0));
            let together = middles
                .iter()
                .map(|&m| {
                    middles
                        .iter()
                        .filter(|&&other| apart(m, other) <= MONOSPACED_SLACK)
                        .count()
                })
                .max()
                .unwrap_or(0);
            runs.len() - together <= runs.len() / MONOSPACED_STRAYS
        })
}

fn letters_ink(
    bgra: &[u8],
    width: usize,
    height: usize,
    (x, y, w, h): (usize, usize, usize, usize),
    fg: [i32; 3],
) -> Vec<bool> {
    let like =
        |col: usize, row: usize, within: i32| distance(pixel(bgra, width, col, row), fg) <= within;
    let mut ink: Vec<bool> = (0..w * h)
        .map(|i| like(x + i % w, y + i / w, SAME_FG))
        .collect();
    let mut seen = vec![false; w * h];
    for start in 0..w * h {
        if !ink[start] || seen[start] {
            continue;
        }
        let (mut stretch, mut todo, mut own, mut beyond) = (Vec::new(), vec![start], false, false);
        seen[start] = true;
        while let Some(i) = todo.pop() {
            stretch.push(i);
            let (col, row) = (i % w, i / w);
            own |= like(x + col, y + row, OWN_FG);
            beyond |= (col == 0 && x > 0 && like(x - 1, y + row, SAME_FG))
                || (col + 1 == w && x + w < width && like(x + w, y + row, SAME_FG))
                || (row == 0 && y > 0 && like(x + col, y - 1, SAME_FG))
                || (row + 1 == h && y + h < height && like(x + col, y + h, SAME_FG));
            for j in (row.saturating_sub(1)..(row + 2).min(h))
                .flat_map(|r| (col.saturating_sub(1)..(col + 2).min(w)).map(move |c| r * w + c))
            {
                if ink[j] && !seen[j] {
                    seen[j] = true;
                    todo.push(j);
                }
            }
        }
        if beyond || !own {
            for i in stretch {
                ink[i] = false;
            }
        }
    }
    ink
}

/// Repairs only confirmed glyph pixels on a picture. Sample both sides of each stroke,
/// preferring the direction whose background colors agree. Preserve the captured text if
/// an edge or a texture prevents a local repair.
pub(crate) fn paint_out_letters(
    bgra: &[u8],
    width: usize,
    height: usize,
    (x, y, w, h): (usize, usize, usize, usize),
    fg: [i32; 3],
) -> Backdrop {
    let mut backdrop = Backdrop {
        w: w as i32,
        h: h as i32,
        bgra: Vec::new(),
    };
    let ink = letters_ink(bgra, width, height, (x, y, w, h), fg);
    if !ink.iter().any(|&ink| ink) {
        return backdrop;
    }

    let reach = (h / 3).clamp(3, 12) as i32;
    let mut repaired = vec![0; w * h * 4];
    for (i, _) in ink.iter().enumerate().filter(|&(_, &ink)| ink) {
        let (col, row) = ((x + i % w) as i32, (y + i / w) as i32);
        let at = |c: i32, r: i32| {
            ((0..width as i32).contains(&c) && (0..height as i32).contains(&r))
                .then(|| pixel(bgra, width, c as usize, r as usize))
        };
        let sample = |dx, dy| {
            (1..=reach)
                .map_while(|step| Some((at(col + dx * step, row + dy * step)?, step)))
                .find(|&(color, _)| distance(color, fg) > SAME_FG)
        };
        let pair = [(1, 0), (0, 1)]
            .into_iter()
            .filter_map(|(dx, dy)| {
                let ((a, da), (b, db)) = (sample(-dx, -dy)?, sample(dx, dy)?);
                let difference = distance(a, b);
                if difference > SAME_BG {
                    return None;
                }
                // An edge continuing along this axis is stronger evidence than a flat
                // sample across that edge. Check the neighbors of both endpoints.
                let continuation = [-1, 1]
                    .into_iter()
                    .filter_map(|side| {
                        let (tx, ty) = (dy * side, dx * side);
                        let left = at(col - dx * da + tx, row - dy * da + ty)?;
                        let right = at(col + dx * db + tx, row + dy * db + ty)?;
                        (distance(left, right) <= SAME_BG
                            && distance(left, fg) > SAME_FG
                            && distance(right, fg) > SAME_FG)
                            .then(|| distance(a, left).min(distance(b, right)))
                    })
                    .max()
                    .unwrap_or(0);
                Some(((difference, -continuation, da + db), (a, da, b, db)))
            })
            .min_by_key(|(score, _)| *score);
        let Some((_, (a, da, b, db))) = pair else {
            return backdrop;
        };
        for c in 0..3 {
            repaired[i * 4 + c] = ((a[c] * db + b[c] * da) / (da + db)) as u8;
        }
        repaired[i * 4 + 3] = 255;
    }
    backdrop.bgra = repaired;
    backdrop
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
        self.backdrop = Some(Arc::new(paint_out_letters(
            bgra,
            width,
            height,
            area,
            fg,
        )));
    }

    #[cfg(any(windows, test))]
    pub(crate) fn overlaps(&self, other: &Patch) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }

    #[allow(dead_code)]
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

/// Breaks text into Japanese bunsetsu-like and kinsoku-safe pieces so wrapping keeps kanji,
/// katakana, Latin runs, okurigana/particles, and forbidden start/end punctuation together.
#[cfg(any(windows, test))]
pub(crate) fn pieces_to_break(text: &str) -> Vec<String> {
    #[derive(PartialEq, Clone, Copy)]
    enum Kind {
        Latin,
        Katakana,
        Kanji,
        Hiragana,
        Other,
    }
    let kind = |c: char| match c {
        'ァ'..='ヺ' | 'ー' | 'ｦ'..='ﾟ' => Kind::Katakana,
        'ぁ'..='ゖ' => Kind::Hiragana,
        '一'..='\u{9FFF}' | '々' | '〆' => Kind::Kanji,
        c if c.is_ascii_graphic()
            || c.is_alphanumeric() && !c.is_ascii() && (c as u32) < 0x2000 =>
        {
            Kind::Latin
        }
        _ => Kind::Other,
    };
    let no_start = |c: char| {
        "、。，．・：；？！）」』】〕〉》｝］ー々ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ…‥"
            .contains(c)
    };
    let no_end = |c: char| "（「『【〔〈《｛［".contains(c);
    let mut out: Vec<String> = Vec::new();
    let mut prev: Option<char> = None;
    for cluster in text.graphemes(true) {
        let c = cluster.chars().next().expect("non-empty grapheme");
        let starts = match prev {
            None => true,
            Some(p) if p == ' ' || p == '\n' => true,
            Some(_) if c == ' ' || no_start(c) => false,
            Some(p) if no_end(p) => false,
            Some(p) if kind(c) == Kind::Hiragana => "、。，．！？".contains(p),
            Some(p) => kind(p) != kind(c) || kind(c) == Kind::Other,
        };
        if starts {
            out.push(String::new());
        }
        out.last_mut().expect("piece pushed").push_str(cluster);
        prev = Some(c);
    }
    out
}

/// Use preferred phrase boundaries, and consult Unicode line breaks only when a whole phrase
/// is wider than the column. Preserve explicit line breaks from the translation.
#[cfg(any(windows, test))]
pub(crate) fn wrap_lines_with(
    text: &str,
    width: i32,
    mut width_of: impl FnMut(&str) -> i32,
) -> String {
    let mut lines = Vec::new();
    let mut line = String::new();
    for paragraph in text.split('\n') {
        for piece in pieces_to_break(paragraph.trim_end_matches('\r')) {
            if width_of(piece.trim()) <= width {
                append_piece(&piece, width, &mut width_of, &mut lines, &mut line);
                continue;
            }
            let mut fallback = icu_segmenter::options::LineBreakOptions::default();
            fallback.word_option = Some(LineBreakWordOption::BreakAll);
            let segmenter = LineSegmenter::new_auto(fallback);
            let mut start = 0;
            for end in segmenter.segment_str(&piece).skip(1) {
                let segment = &piece[start..end];
                if width_of(segment.trim()) <= width {
                    append_piece(segment, width, &mut width_of, &mut lines, &mut line);
                } else {
                    for cluster in segment.graphemes(true) {
                        append_piece(cluster, width, &mut width_of, &mut lines, &mut line);
                    }
                }
                start = end;
            }
        }
        lines.push(line.trim_end().to_owned());
        line.clear();
    }
    lines.join("\n")
}

#[cfg(any(windows, test))]
fn append_piece(
    piece: &str,
    width: i32,
    width_of: &mut impl FnMut(&str) -> i32,
    lines: &mut Vec<String>,
    line: &mut String,
) {
    let start = line.len();
    line.push_str(if start == 0 {
        piece.trim_start()
    } else {
        piece
    });
    if start > 0 && width_of(line.trim_end()) > width {
        line.truncate(start);
        lines.push(line.trim_end().to_owned());
        line.clear();
        line.push_str(piece.trim_start());
    }
}

/// A measured layout is carried through to painting without another pass of line breaking.
#[cfg(any(windows, test))]
pub(crate) struct TextLayout {
    pub(crate) text: String,
    pub(crate) width: i32,
    pub(crate) ink_height: i32,
}

#[cfg(any(windows, test))]
impl TextLayout {
    fn line_count(&self) -> i32 {
        self.text.bytes().filter(|&b| b == b'\n').count() as i32 + 1
    }

    fn fits(&self, width: i32, height: i32) -> bool {
        !self.text.is_empty()
            && self.width > 0
            && self.width <= width
            && self.ink_height <= height
    }
}

/// Strips inline `<b>...</b>` emphasis tags and returns the plain text plus byte ranges of bold spans.
#[cfg(any(windows, test))]
pub(crate) fn parse_inline_bold(text: &str) -> (String, Vec<(usize, usize)>) {
    if !text.contains("<b>") && !text.contains("</b>") {
        return (text.to_owned(), Vec::new());
    }
    let mut plain = String::with_capacity(text.len());
    let mut ranges = Vec::new();
    let mut bold_start: Option<usize> = None;
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<b>") {
            if bold_start.is_none() {
                bold_start = Some(plain.len());
            }
            rest = after;
        } else if let Some(after) = rest.strip_prefix("</b>") {
            if let Some(start) = bold_start.take()
                && plain.len() > start
            {
                ranges.push((start, plain.len()));
            }
            rest = after;
        } else {
            let ch = rest.chars().next().unwrap();
            plain.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    if let Some(start) = bold_start
        && plain.len() > start
    {
        ranges.push((start, plain.len()));
    }
    (plain, ranges)
}

/// Maps byte-offset bold ranges from `plain` onto UTF-16 `(start, length)` ranges in `wrapped`.
#[cfg(any(windows, test))]
fn map_bold_ranges_utf16(
    plain: &str,
    byte_ranges: &[(usize, usize)],
    wrapped: &str,
) -> Vec<(u32, u32)> {
    if byte_ranges.is_empty() || wrapped.is_empty() {
        return Vec::new();
    }
    let is_bold_byte = |byte_idx: usize| -> bool {
        byte_ranges
            .iter()
            .any(|&(s, e)| byte_idx >= s && byte_idx < e)
    };
    let mut plain_chars = plain.char_indices().peekable();
    let mut result: Vec<(u32, u32)> = Vec::new();
    let mut utf16_pos = 0u32;
    let mut run_start: Option<u32> = None;

    for wc in wrapped.chars() {
        let len16 = wc.len_utf16() as u32;
        if wc == '\n' || wc == '\r' {
            if let Some(start) = run_start.take()
                && utf16_pos > start
            {
                result.push((start, utf16_pos - start));
            }
            // Skip any matching whitespace consumed when wrapping introduced a line break.
            while let Some(&(_, pc)) = plain_chars.peek() {
                if pc == '\n' || pc == '\r' || pc == ' ' {
                    plain_chars.next();
                    if pc == '\n' {
                        break;
                    }
                } else {
                    break;
                }
            }
            utf16_pos += len16;
            continue;
        }
        let mut bold = false;
        while let Some(&(pidx, pc)) = plain_chars.peek() {
            if pc == wc {
                bold = is_bold_byte(pidx);
                plain_chars.next();
                break;
            }
            if pc == '\r' || pc == '\n' {
                plain_chars.next();
            } else {
                break;
            }
        }
        if bold {
            if run_start.is_none() {
                run_start = Some(utf16_pos);
            }
        } else if let Some(start) = run_start.take()
            && utf16_pos > start
        {
            result.push((start, utf16_pos - start));
        }
        utf16_pos += len16;
    }
    if let Some(start) = run_start
        && utf16_pos > start
    {
        result.push((start, utf16_pos - start));
    }
    result
}

/// Fit the complete translation, starting at the source size and respecting a readable minimum.
/// An empty layout leaves the source visible and the full text available in the reader.
#[cfg(any(windows, test))]
pub(crate) fn fit_patch(
    patch: &mut Patch,
    font_size: f32,
    minimum_font_size: f32,
    mut measure: impl FnMut(f32, i32, &str) -> Option<TextLayout>,
) {
    patch.rendered.clear();
    patch.bold_ranges.clear();
    patch.font_size = font_size;
    patch.text_h = 0;
    if patch
        .backdrop
        .as_ref()
        .is_some_and(|b| !b.bgra.is_empty() && (b.w != patch.w || b.h != patch.h))
    {
        return;
    }
    let (plain_text, bold_byte_ranges) = parse_inline_bold(&patch.text);
    if patch.h == 0 {
        if let Some(layout) = measure(font_size, patch.w, &plain_text) {
            let bold_utf16 = map_bold_ranges_utf16(&plain_text, &bold_byte_ranges, &layout.text);
            finish_fit(patch, font_size, layout, bold_utf16);
        }
        return;
    }

    let sizes = [
        (patch.w, patch.max_h.max(patch.h)),
        (
            patch.max_w,
            patch.max_wide_h.unwrap_or(patch.max_h).max(patch.h),
        ),
    ];
    let rooms = &sizes[..if patch.max_w > patch.w { 2 } else { 1 }];
    let (left, top) = patch.source_inset();
    let mut at_size = |size| {
        let mut wrapped = None;
        for &(width, height) in rooms {
            let available_width = width - left;
            let available_height = height - top;
            if available_width > 0
                && available_height > 0
                && let Some(layout) = measure(size, available_width, &plain_text)
                && layout.fits(available_width, available_height)
            {
                if !patch.one_line || layout.line_count() == 1 {
                    return Some(layout);
                }
                if wrapped.is_none() {
                    wrapped = Some(layout);
                }
            }
        }
        wrapped
    };
    if let Some(layout) = at_size(font_size) {
        let bold_utf16 = map_bold_ranges_utf16(&plain_text, &bold_byte_ranges, &layout.text);
        finish_fit(patch, font_size, layout, bold_utf16);
    } else if minimum_font_size < font_size
        && let Some(mut best) = at_size(minimum_font_size)
    {
        let (mut lower, mut upper) = (minimum_font_size, font_size);
        while upper - lower > 0.5 {
            let size = (lower + upper) * 0.5;
            if let Some(layout) = at_size(size) {
                lower = size;
                best = layout;
            } else {
                upper = size;
            }
        }
        let bold_utf16 = map_bold_ranges_utf16(&plain_text, &bold_byte_ranges, &best.text);
        finish_fit(patch, lower, best, bold_utf16);
    } else if patch.one_line {
        // Fallback for very tight single-line labels: truncate with an ellipsis at minimum size
        // rather than leaving the control untranslated.
        let min_size = minimum_font_size.min(font_size);
        let (max_width, max_height) = rooms
            .last()
            .copied()
            .unwrap_or((patch.w, patch.max_h.max(patch.h)));
        let available_width = max_width - left;
        let available_height = max_height - top;
        if available_width > 0 && available_height > 0 {
            let chars: Vec<char> = plain_text.chars().collect();
            for len in (1..chars.len()).rev() {
                let mut candidate: String = chars[..len].iter().collect();
                candidate.push('…');
                if let Some(layout) = measure(min_size, available_width, &candidate)
                    && layout.line_count() == 1
                    && layout.fits(available_width, available_height)
                {
                    let bold_utf16 =
                        map_bold_ranges_utf16(&plain_text, &bold_byte_ranges, &layout.text);
                    finish_fit(patch, min_size, layout, bold_utf16);
                    break;
                }
            }
        }
    }
}

#[cfg(any(windows, test))]
fn finish_fit(
    patch: &mut Patch,
    font_size: f32,
    layout: TextLayout,
    bold_ranges: Vec<(u32, u32)>,
) {
    let (left, top) = patch.source_inset();
    let new_w = if patch.h == 0 {
        layout.width.max(1)
    } else {
        patch.w.max(layout.width + left)
    };
    if new_w > patch.w && patch.h > 0 {
        let extra = new_w - patch.w;
        patch.x = match patch.align {
            TextAlign::Left => patch.x,
            TextAlign::Center => (patch.x - extra / 2).max(patch.min_x),
            TextAlign::Right => (patch.x + patch.w - new_w).max(patch.min_x),
        };
    }
    patch.w = new_w;
    patch.h = patch.h.max(layout.ink_height + top);
    patch.font_size = font_size;
    patch.text_h = layout.ink_height;
    patch.rendered = layout.text;
    patch.bold_ranges = bold_ranges;
}

/// Reserve space for other OCR blocks, even before their translations arrive. Each of
/// the two possible widths gets its own height limit so a diagonal neighbor only limits
/// the layout that would actually reach it.
pub(crate) fn limit_growth_to_neighbors(patches: &mut [Patch]) {
    let sources: Vec<_> = patches.iter().map(|p| (p.x, p.y, p.w, p.h)).collect();
    for patch in patches.iter_mut() {
        let orig_left = patch.x;
        let orig_right = patch.x + patch.w;
        let min_x = match patch.align {
            TextAlign::Left => orig_left,
            TextAlign::Center | TextAlign::Right => patch.min_x.min(orig_left),
        };
        let mut exp_left = min_x;
        let mut exp_right = (min_x + patch.max_w).max(orig_right);
        for &(nx, ny, nw, nh) in &sources {
            if ny < patch.y + patch.h && patch.y < ny + nh {
                if nx >= orig_right {
                    exp_right = exp_right.min(nx.max(orig_right));
                }
                if nx + nw <= orig_left {
                    exp_left = exp_left.max((nx + nw).min(orig_left));
                }
            }
        }
        if patch.align == TextAlign::Center {
            let sym = (orig_left - exp_left).min(exp_right - orig_right);
            exp_left = orig_left - sym;
            exp_right = orig_right + sym;
        }
        patch.min_x = exp_left;
        patch.max_w = (exp_right - exp_left).max(patch.w);
    }

    let columns: Vec<_> = patches
        .iter()
        .map(|p| {
            let min_x = match p.align {
                TextAlign::Left => p.x,
                TextAlign::Center | TextAlign::Right => p.min_x.min(p.x),
            };
            (min_x, p.y, p.max_w)
        })
        .collect();
    for patch in patches {
        let room_below = |left, width, limit| -> i32 {
            columns
                .iter()
                .filter(|&&(x, y, w)| {
                    y >= patch.y + patch.h - 1 && x < left + width && left < x + w
                })
                .fold(limit, |h: i32, &(_, y, _)| {
                    h.min((y - patch.y).max(patch.h))
                })
        };
        let max_h = room_below(patch.x, patch.w, patch.max_h);
        patch.max_wide_h = (patch.max_w > patch.w).then(|| {
            let wide_left = match patch.align {
                TextAlign::Left => patch.x,
                TextAlign::Center | TextAlign::Right => patch.min_x.min(patch.x),
            };
            room_below(
                wide_left,
                patch.max_w,
                patch.max_wide_h.unwrap_or(patch.max_h),
            )
        });
        patch.max_h = max_h;
    }
}

/// Prevents expanded patches from drawing over neighboring patches and returns the indices
/// whose dimensions were clamped. Picture patches keep their repairs for the fit check.
#[cfg(any(windows, test))]
pub(crate) fn resolve_overlaps(patches: &mut [Patch]) -> Vec<usize> {
    let initial: Vec<(i32, i32)> = patches.iter().map(|p| (p.w, p.h)).collect();
    for i in 0..patches.len() {
        for j in 0..patches.len() {
            if i == j || !patches[i].overlaps(&patches[j]) {
                continue;
            }
            let (ax, ay, aw, ah, a_min_x) = {
                let a = &patches[i];
                (a.x, a.y, a.w, a.h, a.min_x)
            };
            let (bx, by, bw) = {
                let b = &patches[j];
                (b.x, b.y, b.w)
            };
            let same_row = ax < bx && by - ay < ah / 2;
            let same_row_left = bx < ax && (ay - by).abs() < ah.min(patches[j].h) / 2;
            if ay < by && !same_row {
                patches[i].h = (by - ay).max(1);
            } else if same_row && ax < bx {
                patches[i].w = (bx - ax).max(1);
            } else if same_row_left && a_min_x < bx + bw && bx + bw < ax + aw {
                let shift = (bx + bw - ax).max(0);
                patches[i].x = (ax + shift).min(ax + aw - 1);
                patches[i].w = (aw - shift).max(1);
            }
        }
    }
    let mut clamped = Vec::new();
    for (i, patch) in patches.iter().enumerate() {
        if patch.w < initial[i].0 || patch.h < initial[i].1 {
            clamped.push(i);
        }
    }
    clamped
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
