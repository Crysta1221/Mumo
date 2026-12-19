//! Reading order and paragraph reconstruction for recognized lines.

use super::super::patch::{FontFamily, Glyphs, TextAlign};
use super::{Block, Line, is_cjk};

const ROW_GAP: i32 = 8;

#[cfg(windows)]
pub(super) fn reading_order(lines: &mut [Line]) {
    lines.sort_by_key(|l| (l.glyphs.y, l.glyphs.x));
    for i in 1..lines.len() {
        let mut j = i;
        while j > 0
            && same_row(&lines[j - 1].glyphs, &lines[j].glyphs)
            && lines[j].glyphs.x < lines[j - 1].glyphs.x
        {
            lines.swap(j - 1, j);
            j -= 1;
        }
    }
}

fn same_row(a: &Glyphs, b: &Glyphs) -> bool {
    let overlap = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    overlap * 2 > a.h.min(b.h)
}

fn font_size(ink_h: i32, text: &str) -> f32 {
    let effective_h = if ink_h >= 12 {
        ink_h as f32 - 1.0
    } else {
        ink_h as f32
    };
    let has_cjk = text.chars().any(is_cjk);
    let has_latin = text
        .chars()
        .any(|c| c.is_ascii_alphabetic() || c.is_ascii_digit());
    if has_cjk && !has_latin {
        let has_kanji_or_punct = text
            .chars()
            .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c) || "（）「」『』【】".contains(c));
        let ratio = if has_kanji_or_punct { 0.88 } else { 0.82 };
        return (effective_h / ratio).clamp(8.0, 200.0);
    }
    let has = |set: &str| text.chars().any(|c| set.contains(c));
    let tall = has("bdfhiklt!?'\"()/")
        || text
            .chars()
            .any(|c| c.is_uppercase() || c.is_ascii_digit() || !c.is_ascii());
    let deep = if has("gjpqyQ()/")
        || (text.chars().any(|c| ('\u{C0}'..='\u{24F}').contains(&c)) && has("çÇğĞşŞţŢýÿ"))
    {
        0.21
    } else if has(",;") {
        0.12
    } else {
        0.0
    };
    let cap = if has_cjk {
        0.86
    } else if tall {
        0.72
    } else {
        0.52
    };
    (effective_h / (cap + deep)).clamp(8.0, 200.0)
}

fn infer_align(edges: &[(i32, i32)], line_h: i32) -> TextAlign {
    if edges.len() < 2 {
        return TextAlign::Left;
    }
    let spread = |vals: Vec<i32>| -> i32 {
        vals.iter().copied().max().unwrap_or(0) - vals.iter().copied().min().unwrap_or(0)
    };
    let left_spread = spread(edges.iter().map(|&(l, _)| l).collect());
    let center_spread = spread(edges.iter().map(|&(l, r)| (l + r) / 2).collect());
    let right_spread = spread(edges.iter().map(|&(_, r)| r).collect());
    let tol = (line_h / 2).max(3);
    if center_spread <= tol && center_spread * 2 < left_spread {
        TextAlign::Center
    } else if right_spread <= tol && right_spread * 2 < left_spread {
        TextAlign::Right
    } else {
        TextAlign::Left
    }
}

/// Groups wrapped OCR lines into paragraphs and unifies font size, weight, family, slant,
/// and horizontal alignment across row/column labels.
pub(crate) fn paragraphs(lines: &[Line]) -> Vec<Block> {
    const COLUMNS: usize = 8;
    struct BlockAcc<'a> {
        last: &'a Line,
        em_sum: f32,
        weights: Vec<u16>,
        italic_count: usize,
        serif_count: usize,
        mono_count: usize,
        edges: Vec<(i32, i32)>,
        avg_line_h: i32,
    }
    let mut out: Vec<Block> = Vec::new();
    let mut ends: Vec<BlockAcc<'_>> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let (g, em) = (&line.glyphs, font_size(line.glyphs.letters, &line.text));
        let around = |a: &Line| {
            let (a, near) = (
                &a.glyphs,
                &lines[i.saturating_sub(3)..(i + 3).min(lines.len())],
            );
            let column = |n: &Glyphs| {
                (a.x - n.x).abs() <= a.h * 3 || (a.x * 2 + a.w - n.x * 2 - n.w).abs() <= a.h * 2
            };
            near.iter()
                .map(|n| &n.glyphs)
                .filter(|n| (a.h - n.h).abs() * 3 <= a.h.max(n.h) && column(n))
                .map(|n| n.x + n.w)
                .max()
                .unwrap_or(0)
        };
        let found = (out.len().saturating_sub(COLUMNS)..out.len())
            .rev()
            .find(|&k| {
                continues(
                    ends[k].last,
                    line,
                    out[k].glyphs.x + out[k].glyphs.w,
                    around(ends[k].last),
                )
            });
        match found {
            Some(k) => {
                let block = &mut out[k];
                let hyphen =
                    block.text.ends_with('-') && line.text.starts_with(|c: char| c.is_lowercase());
                if hyphen {
                    block.text.pop();
                } else if !(block.text.ends_with(is_cjk) && line.text.starts_with(is_cjk)) {
                    block.text.push(' ');
                }
                block.text.push_str(&line.text);
                let b = &mut block.glyphs;
                b.picture |= g.picture;
                let (right, bottom) = ((b.x + b.w).max(g.x + g.w), (b.y + b.h).max(g.y + g.h));
                (b.x, b.y) = (b.x.min(g.x), b.y.min(g.y));
                (b.w, b.h) = (right - b.x, bottom - b.y);
                block.lines += 1;
                block.line_spacing = Some((g.y - b.y) as f32 / (block.lines - 1) as f32);
                let acc = &mut ends[k];
                acc.last = line;
                acc.em_sum += em;
                acc.weights.push(g.weight());
                acc.italic_count += usize::from(g.italic);
                acc.serif_count += usize::from(g.family == FontFamily::Serif);
                acc.mono_count += usize::from(g.family == FontFamily::Mono);
                // A trimmed icon makes this line's horizontal edges unreliable.
                if !g.icon {
                    acc.edges.push((g.x, g.x + g.w));
                }
                let mut ws = acc.weights.clone();
                ws.sort_unstable();
                block.em = acc.em_sum / block.lines as f32;
                block.weight = ws[ws.len() / 2];
                block.italic = acc.italic_count * 2 > block.lines as usize;
                block.family = if acc.mono_count * 2 > block.lines as usize {
                    FontFamily::Mono
                } else if acc.serif_count * 2 > block.lines as usize {
                    FontFamily::Serif
                } else {
                    FontFamily::Sans
                };
                block.align = infer_align(&acc.edges, acc.avg_line_h.max(g.h));
            }
            None => {
                let weight = g.weight();
                out.push(Block {
                    glyphs: *g,
                    lines: 1,
                    line_spacing: None,
                    em,
                    weight,
                    family: g.family,
                    italic: g.italic,
                    align: TextAlign::Left,
                    text: line.text.clone(),
                });
                ends.push(BlockAcc {
                    last: line,
                    em_sum: em,
                    weights: vec![weight],
                    italic_count: usize::from(g.italic),
                    serif_count: usize::from(g.family == FontFamily::Serif),
                    mono_count: usize::from(g.family == FontFamily::Mono),
                    edges: (!g.icon).then_some((g.x, g.x + g.w)).into_iter().collect(),
                    avg_line_h: g.h,
                });
            }
        }
    }
    match_rows(&mut out);
    match_columns(&mut out);
    out
}

fn match_rows(blocks: &mut [Block]) {
    let alike = |a: &Block, b: &Block| {
        let (ga, gb) = (&a.glyphs, &b.glyphs);
        let h = ga.h.max(gb.h);
        let aligned = (ga.y - gb.y).abs() * 4 <= h && (ga.y + ga.h - gb.y - gb.h).abs() * 3 <= h;
        let gap = (ga.x.max(gb.x) - (ga.x + ga.w).min(gb.x + gb.w)).max(0);
        let colours = ga.same_style(gb)
            || (ga.picture && gb.picture)
            || ((ga.picture || gb.picture) && ga.same_fg(gb));
        a.lines == 1 && b.lines == 1 && aligned && colours && gap <= h * ROW_GAP
    };
    for members in groups(blocks, alike).into_iter().filter(|m| m.len() > 1) {
        let mut ems: Vec<f32> = members.iter().map(|&i| blocks[i].em).collect();
        ems.sort_by(f32::total_cmp);
        let middle = ems[ems.len() / 2];
        let mut weights: Vec<u16> = members.iter().map(|&i| blocks[i].weight).collect();
        weights.sort_unstable();
        let mid_weight = weights[weights.len() / 2];
        let bolds = members.iter().filter(|&&i| blocks[i].weight >= 700).count() * 2;
        let all = members.len();
        for i in members {
            if blocks[i].em.max(middle) <= blocks[i].em.min(middle) * 2.0 {
                blocks[i].em = middle;
                if bolds != all {
                    blocks[i].weight = mid_weight;
                }
            }
        }
    }
}

fn match_columns(blocks: &mut [Block]) {
    const NEAR_PERCENT: f32 = 0.15;
    let alike = |a: &Block, b: &Block| {
        let (ga, gb) = (&a.glyphs, &b.glyphs);
        let h = ga.h.max(gb.h);
        let aligned =
            (ga.x - gb.x).abs() * 2 <= h || (ga.x * 2 + ga.w - gb.x * 2 - gb.w).abs() <= h;
        let gap = (ga.y.max(gb.y) - (ga.y + ga.h).min(gb.y + gb.h)).max(0);
        let colours = ga.same_style(gb) || ((ga.picture || gb.picture) && ga.same_fg(gb));
        a.lines == 1
            && b.lines == 1
            && (a.weight >= 700) == (b.weight >= 700)
            && aligned
            && colours
            && gap <= h * ROW_GAP
    };
    for members in groups(blocks, alike).into_iter().filter(|m| m.len() > 1) {
        let edges: Vec<(i32, i32)> = members
            .iter()
            .map(|&i| (blocks[i].glyphs.x, blocks[i].glyphs.x + blocks[i].glyphs.w))
            .collect();
        let line_h = members
            .iter()
            .map(|&i| blocks[i].glyphs.h)
            .max()
            .unwrap_or(12);
        let col_align = infer_align(&edges, line_h);
        if col_align != TextAlign::Left {
            for &i in &members {
                blocks[i].align = col_align;
            }
        }
        if members.len() > 2 {
            let mut ems: Vec<f32> = members.iter().map(|&i| blocks[i].em).collect();
            ems.sort_by(f32::total_cmp);
            let middle = ems[ems.len() / 2];
            for i in members {
                if (blocks[i].em - middle).abs() <= middle * NEAR_PERCENT {
                    blocks[i].em = middle;
                }
            }
        }
    }
}

fn groups(blocks: &[Block], alike: impl Fn(&Block, &Block) -> bool) -> Vec<Vec<usize>> {
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }

    let n = blocks.len();
    let mut parent: Vec<usize> = (0..n).collect();
    for i in 0..n {
        for j in i + 1..n {
            let ri = find(&mut parent, i);
            let rj = find(&mut parent, j);
            if ri != rj && alike(&blocks[i], &blocks[j]) {
                if ri < rj {
                    parent[rj] = ri;
                } else {
                    parent[ri] = rj;
                }
            }
        }
    }

    let mut bucket_index = vec![usize::MAX; n];
    let mut out: Vec<Vec<usize>> = Vec::new();
    for i in 0..n {
        let root = find(&mut parent, i);
        let idx = bucket_index[root];
        if idx == usize::MAX {
            bucket_index[root] = out.len();
            out.push(vec![i]);
        } else {
            out[idx].push(i);
        }
    }
    out
}

fn continues(line_a: &Line, line_b: &Line, para_right: i32, around_right: i32) -> bool {
    let (a, b) = (&line_a.glyphs, &line_b.glyphs);
    let h = a.h.max(b.h);
    let gap = b.y - (a.y + a.h);
    let (em_a, em_b) = (
        font_size(a.letters, &line_a.text),
        font_size(b.letters, &line_b.text),
    );
    let similar_height = (a.h - b.h).abs() * 3 <= h || (em_a - em_b).abs() * 3.0 <= em_a.max(em_b);
    let same_column = (a.x + a.w).min(b.x + b.w) > a.x.max(b.x);
    let lined_up = (a.x - b.x).abs() <= h * 3
        || (a.x * 2 + a.w - b.x * 2 - b.w).abs() <= h * 2
        || (a.x + a.w - b.x - b.w).abs() <= h;
    let alike = a.same_style(b) || ((a.picture || b.picture) && a.same_fg(b));
    let filled = a.w * 2 >= b.w;
    if same_row(a, b)
        || gap * 10 > h * 11
        || !similar_height
        || !same_column
        || !lined_up
        || !alike
        || !filled
    {
        return false;
    }
    let first_word = line_b.text.split(' ').next().unwrap_or("").chars().count() + 1;
    let word_w = b.w * first_word as i32 / line_b.text.chars().count().max(1) as i32;
    let wrapped = a.x + a.w + word_w > para_right.max(around_right).max(b.x + b.w);
    if line_b.text.starts_with(|c: char| c.is_lowercase()) {
        return wrapped
            && !line_a
                .text
                .trim_end()
                .ends_with(['.', '!', '?', '。', '！', '？']);
    }
    if line_a.text.ends_with(is_cjk) && line_b.text.starts_with(is_cjk) {
        return a.x + a.w + h > para_right.max(b.x + b.w);
    }
    if line_a.text.split(' ').count() < 4 {
        return false;
    }
    wrapped
}

#[cfg(test)]
mod tests;
