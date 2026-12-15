//! Translated-text layout: wrapping, sizing, and collision limits.

#[cfg(any(windows, test))]
use icu_segmenter::{LineSegmenter, options::LineBreakWordOption};
#[cfg(any(windows, test))]
use unicode_segmentation::UnicodeSegmentation;

use super::{Patch, TextAlign};

/// Breaks text into Japanese bunsetsu-like and kinsoku-safe pieces so wrapping keeps kanji,
/// katakana, Latin runs, okurigana/particles, and forbidden start/end punctuation together.
#[cfg(any(windows, test))]
pub(super) fn pieces_to_break(text: &str) -> Vec<String> {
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
    let mut fallback_segmenter = None;
    for paragraph in text.split('\n') {
        for piece in pieces_to_break(paragraph.trim_end_matches('\r')) {
            if width_of(piece.trim()) <= width {
                append_piece(&piece, width, &mut width_of, &mut lines, &mut line);
                continue;
            }
            let segmenter = fallback_segmenter.get_or_insert_with(|| {
                let mut fallback = icu_segmenter::options::LineBreakOptions::default();
                fallback.word_option = Some(LineBreakWordOption::BreakAll);
                LineSegmenter::new_auto(fallback)
            });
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
        !self.text.is_empty() && self.width > 0 && self.width <= width && self.ink_height <= height
    }
}

/// Strips inline `<b>...</b>` emphasis tags and returns the plain text plus byte ranges of bold spans.
#[cfg(any(windows, test))]
fn parse_inline_bold(text: &str) -> (String, Vec<(usize, usize)>) {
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
fn finish_fit(patch: &mut Patch, font_size: f32, layout: TextLayout, bold_ranges: Vec<(u32, u32)>) {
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
