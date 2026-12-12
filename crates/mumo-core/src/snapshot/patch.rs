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
mod tests {
    use super::*;

    const WHITE: [u8; 3] = [255, 255, 255];
    const BLACK: [u8; 3] = [0, 0, 0];

    fn canvas(w: usize, h: usize, color: [u8; 3]) -> Vec<u8> {
        (0..w * h)
            .flat_map(|_| [color[0], color[1], color[2], 0])
            .collect()
    }

    fn paint(
        img: &mut [u8],
        w: usize,
        (x0, y0, x1, y1): (usize, usize, usize, usize),
        color: [u8; 3],
        step: usize,
    ) {
        for y in y0..y1 {
            for x in (x0..x1).step_by(step) {
                img[(y * w + x) * 4..][..3].copy_from_slice(&color);
            }
        }
    }

    #[test]
    fn samples_bg_fg_and_detects_picture_and_bold_stems() {
        let mut img = canvas(200, 100, [0x10, 0x20, 0x30]);
        paint(&mut img, 200, (50, 40, 150, 60), [0xF0, 0xE0, 0xD0], 3);
        let g = glyphs(&img, 200, 100, (30, 20, 150, 60), Some("word")).unwrap();
        assert_eq!((g.bg, g.fg), ([0x10, 0x20, 0x30], [0xF0, 0xE0, 0xD0]));
        assert_eq!((g.x, g.y, g.w, g.h), (50, 40, 100, 20));
        assert!(!g.picture);

        for stem in [1, 2] {
            let mut bold_img = canvas(80, 28, WHITE);
            for x in (8..72).step_by(10) {
                paint(&mut bold_img, 80, (x, 7, x + stem + 2, 21), [128; 3], 1);
                paint(&mut bold_img, 80, (x + 1, 8, x + stem + 1, 20), BLACK, 1);
            }
            let g = glyphs(&bold_img, 80, 28, (0, 0, 80, 28), None).unwrap();
            assert!(!g.picture);
            assert_eq!(g.bold(), stem == 2);
        }
    }

    #[test]
    fn trims_vertical_rules_and_leading_icons() {
        let mut img = canvas(200, 40, WHITE);
        paint(&mut img, 200, (2, 0, 3, 40), BLACK, 1);
        paint(&mut img, 200, (8, 8, 24, 30), BLACK, 1);
        paint(&mut img, 200, (40, 14, 180, 26), BLACK, 3);
        let g = glyphs(&img, 200, 40, (0, 0, 200, 40), Some("Projects")).unwrap();
        assert_eq!((g.x, g.y, g.h, g.icon), (40, 14, 12, true));
    }

    #[test]
    fn samples_faint_colored_strokes_without_using_a_stray_pixel() {
        let mut img = canvas(100, 30, [40, 40, 40]);
        paint(&mut img, 100, (16, 8, 86, 22), [52, 67, 53], 4);
        paint(&mut img, 100, (24, 14, 25, 15), [255, 0, 0], 1);

        let g = glyphs(&img, 100, 30, (0, 0, 100, 30), None).unwrap();
        assert_eq!(g.bg, [40, 40, 40]);
        assert_eq!(g.fg, [52, 67, 53]);
        assert_eq!((g.x, g.y, g.w, g.h), (16, 8, 69, 14));
    }

    #[test]
    fn split_at_gaps_separates_wide_menu_items_but_keeps_normal_prose() {
        let mut menu = canvas(300, 40, WHITE);
        paint(&mut menu, 300, (10, 12, 46, 28), BLACK, 3);
        paint(&mut menu, 300, (120, 12, 160, 28), BLACK, 3);
        paint(&mut menu, 300, (235, 12, 280, 28), BLACK, 3);
        let pieces = split_at_gaps(&menu, 300, 40, (0, 0, 300, 40), "File Edit View");
        assert_eq!(pieces.len(), 3, "{pieces:?}");

        let mut prose = canvas(200, 40, WHITE);
        paint(&mut prose, 200, (10, 12, 50, 28), BLACK, 3);
        paint(&mut prose, 200, (56, 12, 96, 28), BLACK, 3);
        paint(&mut prose, 200, (102, 12, 145, 28), BLACK, 3);
        let kept = split_at_gaps(&prose, 200, 40, (0, 0, 200, 40), "Save your work");
        assert_eq!(kept.len(), 1, "{kept:?}");
    }

    #[test]
    fn measures_adjacent_free_space_for_one_line_and_paragraphs() {
        let mut img = canvas(300, 60, WHITE);
        paint(&mut img, 300, (10, 10, 61, 30), BLACK, 3);
        paint(&mut img, 300, (200, 0, 201, 60), BLACK, 1);
        let g = glyphs(&img, 300, 60, (5, 5, 100, 30), Some("word")).unwrap();
        let mut block = Block {
            glyphs: g,
            lines: 1,
            line_spacing: None,
            em: 20.0,
            weight: 400,
            family: FontFamily::Sans,
            italic: false,
            align: TextAlign::Left,
            text: "x".into(),
        };
        let single = Patch::new(&img, 300, 60, &block, "訳".into());
        assert_eq!(single.max_w, 190);
        assert_eq!(single.y + single.max_h, 58);
        block.lines = 2;
        let p = Patch::new(&img, 300, 60, &block, "訳".into());
        assert_eq!(p.max_w, p.w + p.w / 2);
    }

    #[test]
    fn picture_without_confirmed_ink_does_not_create_an_opaque_backdrop() {
        let (w, h) = (40usize, 20usize);
        let mut img = canvas(w, h, WHITE);
        for p in img.chunks_mut(4) {
            p.copy_from_slice(&[255, 0, 255, 255]);
        }
        let b = paint_out_letters(&img, w, h, (5, 5, 20, 10), [255; 3]);
        assert!(b.bgra.is_empty());
        assert_ne!(colorref([255, 0, 255]), KEY_COLOR);
    }

    #[test]
    fn japanese_kinsoku_breaks_between_bunsetsu_and_wraps_cleanly() {
        assert_eq!(
            pieces_to_break("ウェブ向けプロジェクト"),
            ["ウェブ", "向け", "プロジェクト"]
        );
        assert_eq!(
            pieces_to_break("設定を保存してください。"),
            ["設定を", "保存してください。"]
        );
        assert_eq!(
            pieces_to_break("Save your work"),
            ["Save ", "your ", "work"]
        );
        assert_eq!(
            pieces_to_break("ページ（project.microsoft.com）で確認、それから"),
            [
                "ページ",
                "（project.microsoft.com）で",
                "確認、",
                "それから"
            ]
        );

        let wrapped = wrap_lines_with("設定を保存してください。", 150, |s| {
            s.chars().count() as i32 * 16
        });
        assert_eq!(wrapped, "設定を\n保存してください。");
    }

    fn measure(font_size: f32, max_w: i32, text: &str) -> Option<TextLayout> {
        let char_w = |s: &str| {
            s.graphemes(true)
                .map(|cluster| {
                    let base = if cluster.is_ascii() {
                        font_size * 0.6
                    } else {
                        font_size
                    };
                    base.round().max(1.0) as i32
                })
                .sum::<i32>()
        };
        let text = wrap_lines_with(text, max_w, char_w);
        let width = text.lines().map(char_w).max().unwrap_or(0);
        let ink_height = (text.lines().count() as f32 * (font_size + 2.0)).ceil() as i32;
        Some(TextLayout {
            text,
            width,
            ink_height,
        })
    }

    #[test]
    fn fit_uses_blank_space_at_source_size() {
        // Stage 1: single line spreads horizontally into max_w.
        let mut p = Patch {
            w: 60,
            max_w: 220,
            h: 22,
            em: 16.0,
            one_line: true,
            text: "設定を保存する".into(),
            ..Patch::status("", 60)
        };
        fit_patch(&mut p, 16.0, 16.0, measure);
        assert_eq!(p.font_size, 16.0);
        assert!(p.w > 60);
        assert!(p.text_h <= p.h);

        // A paragraph grows vertically into max_h.
        let mut para = Patch {
            w: 120,
            max_w: 120,
            h: 40,
            max_h: 110,
            em: 16.0,
            one_line: false,
            text: "ツール呼び出しにより、モデルは予測可能な形式で返します。".into(),
            ..Patch::status("", 120)
        };
        fit_patch(&mut para, 16.0, 16.0, measure);
        assert_eq!(para.font_size, 16.0);
        assert!(para.h > 40);
        assert!(para.text_h <= para.h);
    }

    #[test]
    fn a_diagonal_neighbor_limits_only_the_wider_layout() {
        let heading = Patch {
            x: 10,
            y: 10,
            w: 40,
            h: 20,
            max_w: 90,
            max_h: 70,
            em: 16.0,
            ..Patch::status("Title", 40)
        };
        let neighbor = Patch {
            x: 60,
            y: 45,
            w: 40,
            h: 20,
            max_w: 40,
            ..Patch::status("", 40)
        };
        let mut patches = [heading, neighbor];
        limit_growth_to_neighbors(&mut patches);
        let heading = &mut patches[0];
        assert_eq!(heading.max_h, 70);
        assert_eq!(heading.max_wide_h, Some(35));
        fit_patch(heading, 16.0, 16.0, |_, width, _| {
            Some(TextLayout {
                text: "first\nsecond\nthird".into(),
                width,
                ink_height: 45,
            })
        });
        assert_eq!((heading.w, heading.h, heading.font_size), (40, 45, 16.0));
        assert!(!patches[0].overlaps(&patches[1]));
    }

    #[test]
    fn single_line_label_wraps_without_stretching_the_face() {
        let mut patch = Patch {
            w: 110,
            h: 24,
            max_h: 50,
            em: 20.0,
            one_line: true,
            ..Patch::status("Translation", 110)
        };
        fit_patch(&mut patch, 20.0, 20.0, measure);
        assert_eq!(patch.font_size, 20.0);
        assert_eq!(patch.h, 44);
        assert_eq!(patch.rendered, "Translati\non");
    }

    #[test]
    fn wraps_oversized_text_without_breaking_graphemes_or_leading_with_punctuation() {
        let width_of = |s: &str| s.graphemes(true).count() as i32;
        assert_eq!(
            wrap_lines_with("アンチエイリアス、", 5, width_of),
            "アンチエイ\nリアス、"
        );
        assert_eq!(
            wrap_lines_with("ab e\u{301}z", 3, width_of),
            "ab\ne\u{301}z"
        );
        let text = "a 👩‍💻b";
        assert_eq!(wrap_lines_with(text, 2, width_of), "a\n👩‍💻b");
    }

    #[test]
    fn width_and_height_expansion_cannot_cover_a_busy_corner() {
        let mut img = canvas(300, 100, WHITE);
        paint(&mut img, 300, (10, 10, 61, 26), BLACK, 3);
        paint(&mut img, 300, (85, 45, 170, 69), BLACK, 1);
        let glyphs = glyphs(&img, 300, 100, (7, 8, 70, 23), Some("Save")).unwrap();
        let block = Block {
            glyphs,
            lines: 1,
            line_spacing: None,
            em: 18.0,
            weight: 400,
            family: FontFamily::Sans,
            italic: false,
            align: TextAlign::Left,
            text: "Save".into(),
        };
        let patch = Patch::new(&img, 300, 100, &block, "保存する".into());

        assert!(patch.max_w > 170 - patch.x);
        assert_eq!(patch.y + patch.max_h, 98);
        assert_eq!(patch.y + patch.max_wide_h.unwrap(), 43);
    }

    #[test]
    fn centered_and_right_aligned_patches_expand_without_drifting() {
        let img = canvas(300, 80, WHITE);
        let base_glyphs = Glyphs {
            x: 120,
            y: 20,
            w: 60,
            h: 20,
            letters: 20,
            bg: [255; 3],
            fg: [0; 3],
            stem: 2,
            family: FontFamily::Sans,
            italic: false,
            icon: false,
            picture: false,
        };
        let centered_block = Block {
            glyphs: base_glyphs,
            lines: 1,
            line_spacing: None,
            em: 16.0,
            weight: 400,
            family: FontFamily::Sans,
            italic: false,
            align: TextAlign::Center,
            text: "Save".into(),
        };
        let mut centered = Patch::new(&img, 300, 80, &centered_block, "設定を保存する".into());
        assert!(centered.min_x < centered.x);
        fit_patch(&mut centered, 16.0, 16.0, measure);
        assert_eq!(centered.x + centered.w / 2, 150);

        let right_block = Block {
            align: TextAlign::Right,
            ..centered_block
        };
        let mut right = Patch::new(&img, 300, 80, &right_block, "設定を保存する".into());
        let orig_right = right.x + right.w;
        fit_patch(&mut right, 16.0, 16.0, measure);
        assert_eq!(right.x + right.w, orig_right);
    }

    #[test]
    fn crowded_overlay_preserves_the_source_size_and_keeps_the_full_text() {
        let text = "翻訳テキストを保存する";
        let mut p = Patch {
            x: 10,
            y: 10,
            w: 60,
            h: 40,
            max_h: 40,
            em: 28.0,
            text: text.into(),
            ..Patch::status("", 60)
        };
        fit_patch(&mut p, 28.0, 28.0, measure);
        assert_eq!(p.font_size, 28.0);
        assert_eq!(p.h, 40);
        assert!(p.rendered.is_empty());
        assert_eq!(p.text, text);
    }

    #[test]
    fn a_refit_without_room_for_readable_text_clears_the_overlay() {
        let mut patch = Patch {
            h: 22,
            em: 20.0,
            ..Patch::status("全文は残る", 120)
        };
        fit_patch(&mut patch, 20.0, 20.0, measure);
        assert_eq!(patch.rendered, patch.text);

        patch.w = 8;
        patch.max_w = 8;
        fit_patch(&mut patch, 20.0, 20.0, measure);
        assert!(patch.rendered.is_empty());
        assert_eq!(patch.text, "全文は残る");
    }

    #[test]
    fn detects_bold_serif_and_italic_styles() {
        let mut p = Patch {
            x: 10,
            y: 10,
            h: 70,
            ..Patch::status("first line", 60)
        };
        // High-DPI regular stem (4px at letters=28) is not bold; genuinely thick stem (7px) is bold.
        let regular_200 = Glyphs {
            x: 0,
            y: 0,
            w: 100,
            h: 28,
            letters: 28,
            bg: [255; 3],
            fg: [0; 3],
            stem: 4,
            family: FontFamily::Sans,
            italic: false,
            icon: false,
            picture: false,
        };
        assert!(!regular_200.bold());
        assert_eq!(regular_200.weight(), 400);
        let bold_200 = Glyphs {
            stem: 7,
            ..regular_200
        };
        assert!(bold_200.bold());
        assert_eq!(bold_200.weight(), 700);

        // Synthetic upright sans vs flared serif stems.
        let mut sans_img = canvas(100, 32, WHITE);
        let mut serif_img = canvas(100, 32, WHITE);
        for &sx in &[12usize, 30, 48, 66] {
            paint(&mut sans_img, 100, (sx, 6, sx + 3, 24), BLACK, 1);
            paint(&mut serif_img, 100, (sx, 6, sx + 3, 24), BLACK, 1);
            paint(&mut serif_img, 100, (sx - 2, 22, sx + 5, 24), BLACK, 1);
            paint(&mut serif_img, 100, (sx - 2, 6, sx + 5, 8), BLACK, 1);
        }
        assert_eq!(
            glyphs(&sans_img, 100, 32, (0, 0, 100, 32), None)
                .unwrap()
                .family,
            FontFamily::Sans
        );
        assert_eq!(
            glyphs(&serif_img, 100, 32, (0, 0, 100, 32), None)
                .unwrap()
                .family,
            FontFamily::Serif
        );

        // Long crossbars and squared counters in Gothic text are not serifs.
        let mut gothic_img = canvas(100, 32, WHITE);
        for x in [8, 29, 52, 75] {
            paint(&mut gothic_img, 100, (x, 6, x + 14, 8), BLACK, 1);
            paint(&mut gothic_img, 100, (x, 22, x + 14, 24), BLACK, 1);
            paint(&mut gothic_img, 100, (x, 8, x + 2, 22), BLACK, 1);
            paint(&mut gothic_img, 100, (x + 12, 8, x + 14, 22), BLACK, 1);
        }
        assert_eq!(
            glyphs(&gothic_img, 100, 32, (0, 0, 100, 32), Some("国回日目"))
                .unwrap()
                .family,
            FontFamily::Sans
        );

        // Synthetic forward-slanted italic strokes vs upright strokes.
        let mut italic_img = canvas(100, 32, WHITE);
        for &sx in &[16usize, 34, 52, 70] {
            for y in 6..24 {
                let x = sx + (24 - y) / 3;
                paint(&mut italic_img, 100, (x, y, x + 2, y + 1), BLACK, 1);
            }
        }
        assert!(
            glyphs(&italic_img, 100, 32, (0, 0, 100, 32), None)
                .unwrap()
                .italic
        );
        assert!(
            !glyphs(&sans_img, 100, 32, (0, 0, 100, 32), None)
                .unwrap()
                .italic
        );

        // A clamped picture patch must not fall back to a solid fill.
        let backdrop = Arc::new(Backdrop {
            w: 60,
            h: 24,
            bgra: vec![0; 60 * 24 * 4],
        });
        p.backdrop = Some(backdrop);
        let neighbor = Patch {
            x: 10,
            y: 60,
            w: 60,
            h: 24,
            ..Patch::status("下", 60)
        };
        let mut patches = vec![p, neighbor];
        assert!(patches[0].overlaps(&patches[1]));
        let clamped = resolve_overlaps(&mut patches);
        assert_eq!(clamped, vec![0]);
        assert!(!patches[0].overlaps(&patches[1]));
        assert_eq!(patches[0].y + patches[0].h, patches[1].y);
        assert!(patches[0].backdrop.is_some());
        fit_patch(&mut patches[0], 20.0, 20.0, |_, _, _| panic!("picture repair was clipped"));
        assert!(patches[0].rendered.is_empty());
    }

    #[test]
    fn picture_repair_keeps_background_detail_and_ignores_connected_scenery() {
        let (w, h) = (30, 20);
        let base = [10, 25, 40];
        let stripe = [95, 65, 30];
        let mut img = canvas(w, h, base);
        paint(&mut img, w, (10, 0, 12, h), stripe, 1);
        paint(&mut img, w, (9, 7, 13, 11), WHITE, 1);
        // A white object crosses the repair boundary and is not part of the glyph.
        paint(&mut img, w, (20, 6, 28, 12), WHITE, 1);

        let (x, y, bw, bh) = (6, 4, 17, 12);
        let b = paint_out_letters(&img, w, h, (x, y, bw, bh), [255; 3]);
        assert_eq!(b.bgra.len(), bw * bh * 4);
        for (i, &p) in b.bgra.as_chunks::<4>().0.iter().enumerate() {
            let (col, row) = (x + i % bw, y + i / bw);
            if (9..13).contains(&col) && (7..11).contains(&row) {
                let expected = if (10..12).contains(&col) { stripe } else { base };
                assert_eq!(p, [expected[0], expected[1], expected[2], 255]);
            } else {
                assert_eq!(p, [0, 0, 0, 0]);
            }
        }
    }

    #[test]
    fn picture_repair_leaves_source_visible_at_an_ambiguous_edge() {
        let (w, h) = (20, 20);
        let mut img = canvas(w, h, [15; 3]);
        paint(&mut img, w, (0, 10, w, h), [65; 3], 1);
        paint(&mut img, w, (10, 0, w, h), [125; 3], 1);
        paint(&mut img, w, (9, 9, 11, 11), WHITE, 1);
        let b = paint_out_letters(&img, w, h, (6, 6, 8, 8), [255; 3]);
        assert!(b.bgra.is_empty());
    }
}
