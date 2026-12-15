// Layout heuristics adapted from @sakutto/pdf 1.13.0. See layout/SAKUTTO-LICENSE.txt.
mod text;

use std::ops::Range;

use super::{
    DocumentBlock, DocumentPage, DocumentRect,
    extract::{PageIr, Run},
};

pub(super) use text::math_font;

struct Line {
    block: DocumentBlock,
    table_cell: bool,
    equation: bool,
}

const WORD_GAP: f32 = 0.8;
const JUSTIFIED_WORD_GAP: f32 = 1.4;

fn page_lines(page: &PageIr) -> (Vec<Line>, Option<f32>) {
    let mut runs: Vec<_> = page
        .runs
        .iter()
        .filter(|run| !run.text.trim().is_empty())
        .collect();
    runs.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));

    let mut rows = Vec::new();
    let mut row_start = 0;
    while row_start < runs.len() {
        let anchor = runs[row_start];
        // Compare each candidate with the anchor so tolerances cannot drift across rows.
        let count = runs[row_start + 1..]
            .iter()
            .take_while(|run| run.baseline - anchor.baseline <= anchor.size.min(run.size) * 0.26)
            .count();
        let row_end = row_start + 1 + count;
        let row = &mut runs[row_start..row_end];
        row.sort_by(|a, b| a.bounds.x.total_cmp(&b.bounds.x));
        rows.push(row_start..row_end);
        row_start = row_end;
    }

    // Both passes use the same sorted rows. Narrow gaps reveal the column break;
    // justified text then reclaims wider spaces without crossing that break.
    let tight = segment_rows(page, &runs, &rows, WORD_GAP, None);
    let gutter = column_gutter(&tight, page.width);
    if rows.len() == runs.len() {
        return (tight, gutter);
    }
    drop(tight);
    let lines = segment_rows(page, &runs, &rows, JUSTIFIED_WORD_GAP, gutter);
    (lines, gutter)
}

fn segment_rows(
    page: &PageIr,
    runs: &[&Run],
    rows: &[Range<usize>],
    max_gap: f32,
    gutter: Option<f32>,
) -> Vec<Line> {
    let mut lines = Vec::with_capacity(rows.len());
    for range in rows {
        let row = &runs[range.clone()];
        let first = lines.len();
        for segment in row.chunk_by(|a, b| same_segment(page, a, b, max_gap, gutter)) {
            lines.push(line_from(segment));
        }
        let cells = &mut lines[first..];
        // A value aligned beside a label is evidence of a table row even without ruling.
        if cells
            .iter()
            .skip(1)
            .any(|line| text::numeric(&line.block.source))
        {
            for cell in cells {
                cell.table_cell = true;
            }
        }
    }
    lines
}

fn same_segment(
    page: &PageIr,
    previous: &Run,
    next: &Run,
    max_gap: f32,
    gutter: Option<f32>,
) -> bool {
    let left = previous.bounds;
    let right = next.bounds;
    let em = previous.size.min(next.size);
    let gap = right.x - left.right();
    gap >= -em * 0.25
        && gap <= em * max_gap
        && !gutter.is_some_and(|x| gap >= em * 0.55 && left.right() <= x && right.x >= x)
        && !(gap > em * WORD_GAP
            && (text::numeric(previous.text.trim()) || text::numeric(next.text.trim())))
        && !page.obstacles.iter().any(|rule| {
            rule.width <= 1.5
                && rule.height >= 4.
                && rule.x > left.right() - 0.05
                && rule.x < right.x
                && rule.y < next.baseline
                && rule.bottom() > right.y
        })
}

fn line_from(runs: &[&Run]) -> Line {
    let main = runs
        .iter()
        .max_by(|a, b| a.bounds.width.total_cmp(&b.bounds.width))
        .unwrap();
    let mut source = runs[0].text.clone();
    for pair in runs.windows(2) {
        let gap = pair[1].bounds.x - pair[0].bounds.right();
        text::join(&mut source, &pair[1].text, gap > main.size * 0.12);
    }
    let source = source.split_whitespace().collect::<Vec<_>>().join(" ");
    let math_chars = runs
        .iter()
        .filter(|run| run.math)
        .map(|run| run.text.chars().filter(|c| !c.is_whitespace()).count())
        .sum();
    let ink: Vec<_> = runs.iter().map(|run| run.bounds).collect();
    let bounds = ink.iter().copied().reduce(DocumentRect::union).unwrap();
    let equation = text::equation(&source, math_chars);
    Line {
        table_cell: false,
        equation,
        block: DocumentBlock {
            fixed: equation || text::fixed(&source, &main.style),
            source,
            translation: String::new(),
            bounds,
            size: main.size,
            baseline: Some(main.baseline),
            ink,
            typography: Some(main.style.clone()),
            align: None,
        },
    }
}

pub(super) fn blocks(page: &PageIr) -> DocumentPage {
    let (mut lines, gutter) = page_lines(page);
    protect_equation_scripts(&mut lines);
    let mut blocks = Vec::new();
    let reading_order: Vec<_> = lines.iter().collect();
    if let Some(gutter) = gutter {
        // A title or caption that crosses the gutter starts a separate horizontal band.
        for band in reading_order.chunk_by(|a, b| spans(a, gutter) == spans(b, gutter)) {
            if spans(band[0], gutter) {
                append_paragraphs(page, band, &mut blocks);
            } else {
                let (left, right): (Vec<_>, Vec<_>) = band
                    .iter()
                    .copied()
                    .partition(|line| line.block.bounds.x < gutter);
                append_paragraphs(page, &left, &mut blocks);
                append_paragraphs(page, &right, &mut blocks);
            }
        }
    } else {
        append_paragraphs(page, &reading_order, &mut blocks);
    }
    DocumentPage {
        blocks,
        unsupported: page.unsupported,
    }
}

fn protect_equation_scripts(lines: &mut [Line]) {
    let equations: Vec<_> = lines
        .iter()
        .filter(|line| line.equation)
        .map(|line| {
            (
                line.block.bounds,
                line.block.baseline.unwrap(),
                line.block.size,
            )
        })
        .collect();
    for line in lines.iter_mut().filter(|line| !line.block.fixed) {
        let block = &mut line.block;
        let mut words = block.source.split(|c: char| !c.is_alphabetic());
        if block
            .source
            .chars()
            .filter(|c| !c.is_whitespace())
            .take(9)
            .count()
            > 8
            || words.any(|part| part.chars().take(3).count() == 3)
        {
            continue;
        }
        block.fixed = equations.iter().any(|(bounds, baseline, size)| {
            block.size < size * 0.85
                && (block.baseline.unwrap() - baseline).abs() <= size * 0.68
                && block.bounds.x >= bounds.x - size * 0.4
                && block.bounds.x < bounds.right()
                && block.bounds.right() <= bounds.right() + size * 1.4
        });
    }
}

fn spans(line: &Line, gutter: f32) -> bool {
    let r = line.block.bounds;
    r.x < gutter && r.right() > gutter
}

// A gutter can be supported by overlapping columns even when their baselines never align.
fn column_gutter(lines: &[Line], page_width: f32) -> Option<f32> {
    let body: Vec<_> = lines
        .iter()
        .map(|line| (&line.block, line.table_cell))
        .filter(|(b, cell)| {
            !cell
                && !b.fixed
                && b.bounds.width >= (b.size * 8.).max(page_width * 0.12)
                && text::prose(&b.source)
        })
        .map(|(b, _)| b)
        .collect();
    if body.len() < 4 {
        return None;
    }
    let em = percentile(body.iter().map(|b| b.size).collect(), 0.5)?;
    let mut edges: Vec<_> = body
        .iter()
        .flat_map(|b| [b.bounds.x, b.bounds.right()])
        .collect();
    edges.sort_unstable_by(f32::total_cmp);
    edges
        .windows(2)
        .filter_map(|edge| {
            let width = edge[1] - edge[0];
            if width < em * 0.55 {
                return None;
            }
            let left = || body.iter().copied().filter(|b| b.bounds.right() <= edge[0]);
            let right = || body.iter().copied().filter(|b| b.bounds.x >= edge[1]);
            if (left().count() + right().count()) * 3 < body.len() * 2 {
                return None;
            }
            let (top, bottom) = match (vertical_span(left()), vertical_span(right())) {
                (Some((a, b)), Some((c, d))) => (a.max(c), b.min(d)),
                _ => return None,
            };
            if bottom - top < em * 1.8 {
                return None;
            }
            let overlaps =
                |block: &&DocumentBlock| block.bounds.y < bottom && block.bounds.bottom() > top;
            let support = left()
                .filter(overlaps)
                .count()
                .min(right().filter(overlaps).count());
            (support >= 2).then_some((support, width, edge[0] + width * 0.5))
        })
        .max_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|(_, _, x)| x)
}

fn vertical_span<'a>(mut blocks: impl Iterator<Item = &'a DocumentBlock>) -> Option<(f32, f32)> {
    let first = blocks.next()?.bounds;
    Some(blocks.fold((first.y, first.bottom()), |(top, bottom), b| {
        (top.min(b.bounds.y), bottom.max(b.bounds.bottom()))
    }))
}

fn percentile(mut values: Vec<f32>, fraction: f32) -> Option<f32> {
    values.sort_unstable_by(f32::total_cmp);
    values
        .get(((values.len().saturating_sub(1) as f32) * fraction).round() as usize)
        .copied()
}

fn append_paragraphs(page: &PageIr, lane: &[&Line], blocks: &mut Vec<DocumentBlock>) {
    let leading: Vec<_> = lane
        .windows(2)
        .filter_map(|lines| {
            let a = &lines[0].block;
            let b = &lines[1].block;
            let step = (b.baseline.unwrap() - a.baseline.unwrap()) / b.size;
            (!a.fixed
                && !b.fixed
                && !lines[0].table_cell
                && !lines[1].table_cell
                && (a.bounds.x - b.bounds.x).abs() <= b.size * 0.5
                && (a.size - b.size).abs() <= b.size * 0.12
                && (0.8..=2.15).contains(&step))
            .then_some(step)
        })
        .collect();
    let max_step = if leading.len() >= 3 {
        (percentile(leading, 0.5).unwrap() * 1.18).clamp(1.3, 2.25)
    } else {
        1.65
    };
    let body_width = percentile(
        lane.iter()
            .filter(|line| !line.block.fixed && !line.table_cell && text::prose(&line.block.source))
            .map(|line| line.block.bounds.width)
            .collect(),
        0.75,
    )
    .unwrap_or_default();

    let mut previous = None;
    for &line in lane {
        if let Some(prev) = previous
            && let Some(block) = blocks.last_mut()
            && continues_paragraph(page, block, prev, line, max_step, body_width)
        {
            text::join_wrapped(&mut block.source, &line.block.source);
            block.bounds = block.bounds.union(line.block.bounds);
            block.ink.extend_from_slice(&line.block.ink);
        } else {
            let mut block = line.block.clone();
            if right_aligned(&block, lane) {
                block.align = Some("right".into());
            }
            blocks.push(block);
        }
        previous = Some(line);
    }
}

fn continues_paragraph(
    page: &PageIr,
    block: &DocumentBlock,
    previous: &Line,
    next: &Line,
    max_step: f32,
    body_width: f32,
) -> bool {
    let a = &previous.block;
    let b = &next.block;
    let em = b.size;
    let (left, right) = (a.bounds, b.bounds);
    let step = b.baseline.unwrap() - a.baseline.unwrap();
    let inset = (right.x - left.x) / em;
    let ends = text::ends_sentence(&a.source);
    let caption = text::caption(&block.source);
    let hanging = text::list_start(&block.source) || caption;
    let opens = block.source == a.source;
    let same_edge = inset.abs() <= 0.8;
    let same_center = (left.x + left.width * 0.5 - right.x - right.width * 0.5).abs() <= em * 0.4
        && a.typography
            .as_ref()
            .is_some_and(|style| style.weight >= 600);
    let first_indent = opens && !ends && (-2.5..0.).contains(&inset);
    let hanging_indent = hanging && (0.0..=2.5).contains(&inset);

    !a.fixed
        && !b.fixed
        && !previous.table_cell
        && !next.table_cell
        && a.typography == b.typography
        && (a.size - em).abs() <= em * 0.12
        && (em * 0.8..=em * max_step).contains(&step)
        && !text::heading(&a.source)
        && !text::heading(&b.source)
        && !text::caption(&b.source)
        && !text::list_start(&b.source)
        && !(caption && (ends || text::table_header(&b.source)))
        && !(ends && inset > 0.65 && !hanging)
        && (same_edge || same_center || first_indent || hanging_indent)
        && left.width >= em * 5.
        && (!ends || hanging || left.width >= body_width * 0.72)
        && !page.obstacles.iter().any(|rule| {
            rule.height <= 1.5
                && rule.width >= 4.
                && rule.y > a.baseline.unwrap()
                && rule.y < b.baseline.unwrap()
                && rule.x < left.right().min(right.right())
                && rule.right() > left.x.max(right.x)
        })
}

fn right_aligned(block: &DocumentBlock, lane: &[&Line]) -> bool {
    let r = block.bounds;
    let size = block.size;
    let nearby = lane
        .iter()
        .map(|line| line.block.bounds)
        .filter(|peer| ((peer.y - r.y).abs() > size * 0.5) && ((peer.y - r.y).abs() < size * 7.));
    nearby
        .clone()
        .filter(|peer| {
            (peer.right() - r.right()).abs() < size * 0.3 && (peer.x - r.x).abs() > size * 0.8
        })
        .take(2)
        .count()
        == 2
        && nearby
            .filter(|peer| {
                (peer.x - r.x).abs() < size * 0.4 && (peer.right() - r.right()).abs() > size * 0.8
            })
            .take(2)
            .count()
            < 2
}

pub(super) fn fit_bounds(page: &PageIr, blocks: &[DocumentBlock], index: usize) -> DocumentRect {
    let block = &blocks[index];
    let r = block.bounds;
    let neighbors = blocks
        .iter()
        .enumerate()
        .filter_map(|(i, b)| (i != index).then_some(&b.bounds));
    let mut right = page.width.min(r.right() + block.size * 5.);
    let mut bottom = page.height.min(r.bottom() + block.size * 1.4);
    for o in neighbors.chain(page.obstacles.iter()) {
        if o.x <= r.x && o.y <= r.y && o.right() >= r.right() && o.bottom() >= r.bottom() {
            right = right.min(o.right() - 1.);
            bottom = bottom.min(o.bottom() - 1.);
        }
        if o.x >= r.right() - 0.1 && o.y < r.bottom() && o.bottom() > r.y {
            right = right.min(o.x - 1.);
        }
    }
    if block.align.as_deref() == Some("right") {
        right = right.min(r.right());
    }
    // Use both neighboring columns when identifying a recurring shared gutter.
    let in_column = blocks.iter().filter(|b| {
        (b.bounds.x - r.x).abs() < page.width * 0.008 && b.bounds.width >= page.width * 0.12
    });
    let adjacent = blocks.iter().filter(|b| {
        b.bounds.x > r.right() && b.bounds.x >= page.width * 0.36 && b.bounds.x <= page.width * 0.65
    });
    if in_column.clone().count() >= 3 && adjacent.count() >= 3 {
        right = right.min(
            in_column
                .map(|b| b.bounds.right())
                .fold(r.right(), f32::max),
        );
    }
    for o in blocks
        .iter()
        .enumerate()
        .filter_map(|(i, b)| (i != index).then_some(&b.bounds))
        .chain(&page.obstacles)
    {
        if o.x < right && o.right() > r.x && o.y >= r.bottom() - 0.1 {
            bottom = bottom.min(o.y - 0.8);
        }
    }
    DocumentRect {
        x: r.x,
        y: r.y,
        width: (right - r.x).max(r.width),
        height: (bottom - r.y).max(r.height),
    }
}
