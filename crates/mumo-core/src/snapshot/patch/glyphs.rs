//! Pixel sampling, glyph metrics, and the fast repair of picture backdrops.

#[cfg(any(windows, test))]
use std::collections::HashMap;

#[cfg(any(windows, test))]
use super::FontFamily;
use super::{Backdrop, Glyphs};

pub(super) const GLYPH_DISTANCE: i32 = 64;
pub(super) const FAINT_GLYPH_DISTANCE: i32 = 24;
#[cfg(any(windows, test))]
const EDGE_COLUMNS: usize = 2;
const SAME_BG: i32 = 30;
#[cfg(any(windows, test))]
const FLAT_BG: i32 = 8;
const SAME_FG: i32 = 80;
const OWN_FG: i32 = 30;
const BOLD_STEM: usize = 8;
const MIN_BOLD_STEM: usize = 4;
#[cfg(any(windows, test))]
const MONOSPACED_RUNS: usize = 5;
#[cfg(any(windows, test))]
const MONOSPACED_SLACK: f32 = 0.15;
#[cfg(any(windows, test))]
const MONOSPACED_FEW: usize = 7;
#[cfg(any(windows, test))]
const MONOSPACED_STRAYS: usize = 16;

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

pub(super) fn distance(a: [i32; 3], b: [i32; 3]) -> i32 {
    (0..3).map(|c| (a[c] - b[c]).abs()).sum()
}

pub(super) fn pixel(bgra: &[u8], width: usize, x: usize, y: usize) -> [i32; 3] {
    let p = &bgra[(y * width + x) * 4..][..3];
    [p[0] as i32, p[1] as i32, p[2] as i32]
}

/// Minimum fraction (90%) of border pixels matching the dominant background color to classify
/// a region as having a flat edge.
#[cfg(any(windows, test))]
const FLAT_EDGE_NUM: usize = 9;
#[cfg(any(windows, test))]
const FLAT_EDGE_DEN: usize = 10;
/// Minimum number of box sides (out of 4) that must be flat to treat the background as flat.
#[cfg(any(windows, test))]
const MIN_FLAT_SIDES: usize = 3;
/// Dominant background color must cover at least `1 / PICTURE_BG_DIVISOR` (50%) of the middle
/// band; otherwise, unless edges are flat, the region is treated as text over a picture.
#[cfg(any(windows, test))]
const PICTURE_BG_DIVISOR: u64 = 2;
/// Minimum fraction (70%) of inked rows in a column to classify it as a vertical border/rule.
#[cfg(any(windows, test))]
const RULE_COVERAGE_NUM: usize = 7;
#[cfg(any(windows, test))]
const RULE_COVERAGE_DEN: usize = 10;
/// Minimum inked pixels per row required for a row to belong to a text band.
#[cfg(any(windows, test))]
const MIN_BAND_ROW_INK: usize = 3;

#[cfg(any(windows, test))]
#[derive(Default, Clone, Copy)]
struct ColorBin {
    count: u64,
    b_sum: u64,
    g_sum: u64,
    r_sum: u64,
}

#[cfg(any(windows, test))]
impl ColorBin {
    fn add(&mut self, [b, g, r]: [i32; 3]) {
        self.count += 1;
        self.b_sum += b as u64;
        self.g_sum += g as u64;
        self.r_sum += r as u64;
    }

    fn mean(self) -> [i32; 3] {
        [
            (self.b_sum / self.count) as i32,
            (self.g_sum / self.count) as i32,
            (self.r_sum / self.count) as i32,
        ]
    }
}

#[cfg(any(windows, test))]
fn count_color(bins: &mut HashMap<u16, ColorBin>, bgr: [i32; 3]) {
    let [b, g, r] = bgr;
    bins.entry(((b >> 3) << 10 | (g >> 3) << 5 | r >> 3) as u16)
        .or_default()
        .add(bgr);
}

/// Estimates the dominant background color in `middle`, and classifies whether the box sits on a
/// flat-edged surface or over a picture backdrop.
#[cfg(any(windows, test))]
fn detect_background(
    bgra: &[u8],
    width: usize,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
    middle: &std::ops::Range<usize>,
) -> Option<([i32; 3], bool, bool)> {
    // 5-bit quantized color histogram in the middle band isolates background from thin glyphs.
    let mut bins: HashMap<u16, ColorBin> = HashMap::new();
    for row in middle.clone() {
        for col in x0..x1 {
            count_color(&mut bins, pixel(bgra, width, col, row));
        }
    }
    let (_, &background) = bins.iter().max_by_key(|&(key, bin)| (bin.count, *key))?;
    let mut bg = background.mean();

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
    let flat_edge = sides.iter().map(|s| s.0).sum::<usize>() * FLAT_EDGE_DEN
        >= sides.iter().map(|s| s.2).sum::<usize>() * FLAT_EDGE_NUM
        || sides
            .iter()
            .filter(|&&(_, flat, total)| flat * FLAT_EDGE_DEN >= total * FLAT_EDGE_NUM)
            .count()
            >= MIN_FLAT_SIDES;
    let picture =
        background.count * PICTURE_BG_DIVISOR < (middle.len() * (x1 - x0)) as u64 && !flat_edge;
    if picture {
        bg = [0, 1, 2]
            .map(|c| around.iter().map(|p| p[c]).sum::<i32>() / around.len().max(1) as i32);
    }
    Some((bg, flat_edge, picture))
}

/// Finds the vertical row range `(top, bottom)` with the strongest overlap with `middle` where
/// each active row has at least `MIN_BAND_ROW_INK` inked pixels.
#[cfg(any(windows, test))]
fn find_text_band(
    y0: usize,
    y1: usize,
    middle: &std::ops::Range<usize>,
    cols: &[usize],
    is_ink: impl Fn(usize, usize) -> bool,
) -> Option<(usize, usize)> {
    let (mut found, mut best, mut run_top, mut blank) = (None, i32::MIN, None, 0);
    for row in y0..=y1 {
        if row < y1
            && cols
                .iter()
                .filter(|&&col| is_ink(col, row))
                .take(MIN_BAND_ROW_INK)
                .count()
                == MIN_BAND_ROW_INK
        {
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

    let quarter = (y1 - y0) / 4;
    let middle = y0 + quarter..y1 - quarter;
    let (bg, flat_edge, picture) = detect_background(bgra, width, x0, x1, y0, y1, &middle)?;
    let ink_distance = if flat_edge {
        FAINT_GLYPH_DISTANCE
    } else {
        GLYPH_DISTANCE
    };
    let is_ink = |col: usize, row: usize| distance(pixel(bgra, width, col, row), bg) > ink_distance;

    // Trim vertical borders/rules on flat backgrounds before finding the text band.
    let rows = y1 - y0;
    let is_rule = |col: usize| {
        !picture
            && (y0..y1).filter(|&row| is_ink(col, row)).count() * RULE_COVERAGE_DEN
                >= rows * RULE_COVERAGE_NUM
    };
    let mut cols: Vec<usize> = (x0..x1).filter(|&col| !is_rule(col)).collect();

    let (mut top, mut bottom) = find_text_band(y0, y1, &middle, &cols, is_ink)?;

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
        (top, bottom) = find_text_band(y0, y1, &middle, &cols, is_ink)?;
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
    let mut bins: HashMap<u16, ColorBin> = HashMap::new();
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
    if let Some(support) = bins.values().map(|bin| bin.count).max() {
        fg = bins
            .into_values()
            .filter(|bin| bin.count >= (support / 16).max(2))
            .map(|bin| (bin.mean(), bin.count))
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
        !t.chars()
            .any(|c| c.is_alphabetic() && super::super::ocr::is_cjk(c))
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
        if let (Some(cx_top), Some(cx_bot)) =
            (centroid(top_rows.clone()), centroid(bot_rows.clone()))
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
pub(super) fn paint_out_letters(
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
