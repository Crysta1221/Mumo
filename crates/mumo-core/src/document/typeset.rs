use super::{DocumentBlock, DocumentRect, fonts::FontSet};
use anyhow::{Result, anyhow};
use icu_segmenter::{GraphemeClusterSegmenter, LineSegmenter};
use std::collections::HashMap;

pub(super) struct Placement {
    pub bounds: DocumentRect,
    pub size: f32,
    pub leading: f32,
    pub baseline: f32,
    pub horizontal: f32,
    pub lines: Vec<String>,
}

pub(super) fn fit(
    block: &DocumentBlock,
    expanded: DocumentRect,
    fonts: &FontSet,
    lang: &str,
) -> Result<Placement> {
    let cjk = lang.starts_with("ja") || lang.starts_with("zh") || lang.starts_with("ko");
    let steps: &[f32] = if cjk {
        &[1.22, 1.14, 1.06, 1.0]
    } else {
        &[1.13, 1.06, 1.0]
    };
    let measurer = fonts.measurer();
    let line_segmenter = LineSegmenter::new_auto(Default::default());
    let grapheme_segmenter = GraphemeClusterSegmenter::new();
    let mut widths: HashMap<String, f32> = HashMap::new();
    let mut measure = |s: &str| {
        *widths
            .entry(s.to_string())
            .or_insert_with(|| measurer.width(s))
    };
    let mut try_fit = |bounds: DocumentRect, size: f32, ratio: f32, horizontal: f32| {
        let limit = bounds.width / (size * horizontal);
        let leading = size * ratio;
        let mut lines = Vec::new();
        for paragraph in block.translation.trim().lines() {
            let text = paragraph.trim();
            let mut start = 0;
            let mut prev = 0;
            for end in line_segmenter.segment_str(text).skip(1) {
                if measure(text[start..end].trim()) > limit && prev > start {
                    lines.push(text[start..prev].trim().to_string());
                    start = prev;
                }
                if measure(text[start..end].trim()) > limit {
                    let piece = &text[start..end];
                    let origin = start;
                    let mut prior = start;
                    for boundary in grapheme_segmenter.segment_str(piece).skip(1) {
                        let absolute = origin + boundary;
                        if measure(text[start..absolute].trim()) > limit {
                            if prior == start {
                                return None;
                            }
                            lines.push(text[start..prior].trim().to_string());
                            start = prior;
                        }
                        prior = absolute;
                    }
                    if measure(text[start..end].trim()) > limit {
                        return None;
                    }
                }
                prev = end;
            }
            lines.push(text[start..].trim().to_string());
        }
        let offset = block
            .baseline
            .map(|b| (b - block.bounds.y) * size / block.size)
            .unwrap_or(size * 0.82)
            .clamp(size * 0.65, size);
        let needed = offset + size * 0.18 + leading * (lines.len().saturating_sub(1) as f32);
        (needed <= bounds.height + 0.15 && !lines.is_empty()).then_some(Placement {
            bounds,
            size,
            leading,
            baseline: bounds.y + offset,
            horizontal,
            lines,
        })
    };
    if let Some(p) = try_fit(block.bounds, block.size, steps[0], 1.) {
        return Ok(p);
    }
    for ratio in steps {
        if let Some(p) = try_fit(expanded, block.size, *ratio, 1.) {
            return Ok(p);
        }
    }
    for scale in [0.98, 0.96, 0.94, 0.92] {
        if let Some(p) = try_fit(expanded, block.size, 1., scale) {
            return Ok(p);
        }
    }
    let mut lo = 4.5f32.max(block.size * 0.55).min(block.size);
    let mut hi = block.size;
    let mut best = try_fit(expanded, lo, 1., 0.92).ok_or_else(|| {
        anyhow!(
            "訳文が元の領域に収まりません。訳文を短くしてください。「{}」",
            block.source.chars().take(30).collect::<String>()
        )
    })?;
    for _ in 0..7 {
        let mid = (lo + hi) / 2.;
        if let Some(p) = try_fit(expanded, mid, 1., 0.92) {
            best = p;
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok(best)
}
