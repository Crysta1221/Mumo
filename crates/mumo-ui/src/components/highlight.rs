use std::ops::Range;

use gpui_kit::{
    App, Bounds, Element, GlobalElementId, HighlightStyle, Hitbox, InspectorElementId, LayoutId,
    Pixels, SharedString, StyledText, TextLayout, Window, fill, point, px, size,
};
use mumo_core::theme::{ColorScheme, ThemePalette};

use crate::motion::rgba_alpha;

/// Text element that renders bottom-30% highlighter bands (`transparent 70%`, `primary` 35%/60%)
/// under specified byte ranges cleanly across wrapped lines.
pub struct HighlightText {
    text: SharedString,
    styled: StyledText,
    layout: TextLayout,
    band_ranges: Vec<Range<usize>>,
    band_color: gpui_kit::Hsla,
}

pub fn highlight_band_text(
    text: impl Into<SharedString>,
    styles: Vec<(Range<usize>, HighlightStyle)>,
    band_ranges: Vec<Range<usize>>,
    palette: &ThemePalette,
    scheme: ColorScheme,
) -> HighlightText {
    let text = text.into();
    let alpha = if scheme.is_dark() { 0.60 } else { 0.35 };
    let band_color = rgba_alpha(palette.primary, alpha);
    let styled = if styles.is_empty() {
        StyledText::new(text.clone())
    } else {
        StyledText::new(text.clone()).with_highlights(styles)
    };
    let layout = styled.layout().clone();
    HighlightText {
        text,
        styled,
        layout,
        band_ranges,
        band_color,
    }
}

/// Find UTF-8 byte ranges matching `query` case-insensitively inside `haystack`.
pub fn match_byte_ranges(haystack: &str, query: &str) -> Vec<Range<usize>> {
    find_matches(haystack, query, usize::MAX)
}

/// Find the first UTF-8 byte range matching `query` case-insensitively inside `haystack`.
pub fn first_match_byte_range(haystack: &str, query: &str) -> Vec<Range<usize>> {
    find_matches(haystack, query, 1)
}

fn find_matches(haystack: &str, query: &str, limit: usize) -> Vec<Range<usize>> {
    let needle = query.trim();
    if needle.is_empty() || limit == 0 {
        return Vec::new();
    }
    let needle_chars: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if needle_chars.is_empty() {
        return Vec::new();
    }
    // Match the lowercase stream without expanding the entire document in memory.
    // Each lowered character retains its source byte offset, including expansions.
    let mut prefix = vec![0; needle_chars.len()];
    for i in 1..needle_chars.len() {
        let mut k = prefix[i - 1];
        while k > 0 && needle_chars[i] != needle_chars[k] {
            k = prefix[k - 1];
        }
        prefix[i] = k + usize::from(needle_chars[i] == needle_chars[k]);
    }
    let mut starts = vec![0; needle_chars.len()];
    let mut cursor = 0;
    let mut matched = 0;
    let mut ranges = Vec::new();
    for (offset, ch) in haystack.char_indices() {
        for lower in ch.to_lowercase() {
            starts[cursor] = offset;
            cursor = (cursor + 1) % starts.len();
            while matched > 0 && lower != needle_chars[matched] {
                matched = prefix[matched - 1];
            }
            if lower == needle_chars[matched] {
                matched += 1;
            }
            if matched == needle_chars.len() {
                ranges.push(starts[cursor]..offset + ch.len_utf8());
                if ranges.len() >= limit {
                    return ranges;
                }
                matched = 0;
            }
        }
    }
    ranges
}

impl Element for HighlightText {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<gpui_kit::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.styled.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.styled
            .prepaint(id, inspector_id, bounds, state, window, cx);
        window.insert_hitbox(bounds, gpui_kit::HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.layout.paint_background(window, cx);
        paint_bottom_bands(
            &self.text,
            &self.layout,
            &self.band_ranges,
            self.band_color,
            window,
        );
        let _ = self.layout.paint_foreground(window, cx);
    }
}

pub(crate) fn paint_bottom_bands(
    text: &str,
    layout: &TextLayout,
    ranges: &[Range<usize>],
    color: gpui_kit::Hsla,
    window: &mut Window,
) {
    if ranges.is_empty() || text.is_empty() {
        return;
    }
    let line_height = layout.line_height();
    let band_y_offset = line_height * 0.70;
    let band_height = line_height * 0.30;
    let approx_char_w = line_height * 0.50;

    for range in ranges {
        let start = range.start.min(text.len());
        let end = range.end.min(text.len());
        if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            continue;
        }
        let mut active_line: Option<(Pixels, Pixels, Pixels)> = None;
        for (rel_idx, ch) in text[start..end].char_indices() {
            let char_start = start + rel_idx;
            let char_end = char_start + ch.len_utf8();
            let Some(pos_a) = layout.position_for_index(char_start) else {
                continue;
            };
            let pos_b_opt = layout.position_for_index(char_end);
            let span_end_x = match pos_b_opt {
                Some(pos_b) if (pos_b.y - pos_a.y).abs() <= px(1.0) => pos_b.x,
                _ => pos_a.x + approx_char_w,
            };
            match &mut active_line {
                Some((y, x0, x1)) if (pos_a.y - *y).abs() <= px(1.0) => {
                    if span_end_x > *x1 {
                        *x1 = span_end_x;
                    }
                }
                other => {
                    if let Some((y, x0, x1)) = other.take()
                        && x1 > x0
                    {
                        window.paint_quad(fill(
                            Bounds::new(point(x0, y + band_y_offset), size(x1 - x0, band_height)),
                            color,
                        ));
                    }
                    *other = Some((pos_a.y, pos_a.x, span_end_x));
                }
            }
        }
        if let Some((y, x0, x1)) = active_line
            && x1 > x0
        {
            window.paint_quad(fill(
                Bounds::new(point(x0, y + band_y_offset), size(x1 - x0, band_height)),
                color,
            ));
        }
    }
}

/// Paint rounded inline-code backgrounds using the text shaper's wrap boundaries.
pub(crate) fn paint_code_chips(
    layout: &TextLayout,
    ranges: &[Range<usize>],
    color: gpui_kit::Hsla,
    window: &mut Window,
) {
    if ranges.is_empty() {
        return;
    }
    let origin = layout.bounds().origin;
    let height = layout.line_height();
    let mut line_offset = 0;
    let mut y = origin.y;
    let mut ranges = ranges.iter().peekable();
    for line in layout.line_layouts() {
        let unwrapped = &line.unwrapped_layout;
        let ends = line
            .wrap_boundaries()
            .iter()
            .map(|boundary| unwrapped.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index)
            .chain([line.len()]);
        let mut start = 0;
        for end in ends {
            let x = unwrapped.x_for_index(start);
            while let Some(range) = ranges
                .peek()
                .filter(|range| range.start < line_offset + end)
            {
                let left = range.start.max(line_offset + start) - line_offset;
                let right = range.end.min(line_offset + end) - line_offset;
                if left < right {
                    let x0 = unwrapped.x_for_index(left) - x;
                    let x1 = unwrapped.x_for_index(right) - x;
                    if x1 > x0 {
                        let bounds = Bounds::new(
                            point(origin.x + x0 - px(2.), y + px(1.)),
                            size(x1 - x0 + px(4.), height - px(2.)),
                        );
                        let mut chip = fill(bounds, color);
                        chip.corner_radii = px(4.).into();
                        window.paint_quad(chip);
                    }
                }
                if range.end > line_offset + end {
                    break;
                }
                ranges.next();
            }
            start = end;
            y += height;
        }
        line_offset += line.len() + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_preserves_utf8_offsets_and_skips_overlapping_hits() {
        assert_eq!(match_byte_ranges("aaaabAAAB", "aaab"), vec![1..5, 5..9]);
        assert_eq!(match_byte_ranges("aaaaa", "aa"), vec![0..2, 2..4]);
        assert_eq!(match_byte_ranges("犬İ猫İ", "i\u{307}"), vec![3..5, 8..10]);
        assert_eq!(first_match_byte_range("猫猫猫", " 猫 "), vec![0..3]);
        assert!(match_byte_ranges("abc", " ").is_empty());
        assert!(match_byte_ranges("a", "aa").is_empty());
    }
}
