use anyhow::{Context, Result, anyhow, ensure};
use hayro::kurbo::Affine;
use krilla::{
    Document as Overlay,
    color::rgb,
    geom::{PathBuilder, Point, Rect, Transform},
    num::NormalizedF32,
    page::PageSettings,
    paint::Fill,
    text::TextDirection,
};
use lopdf::{
    Dictionary, Document, Object, ObjectId, Stream,
    content::{Content, Operation},
    dictionary,
};
use std::{io::Write, path::Path};
use tokio_util::sync::CancellationToken;

use super::{
    DocumentPage, DocumentReply, PdfDocument,
    extract::PageIr,
    fonts::FontCache,
    layout::fit_bounds,
    redact::{self, Pass, Selection},
    typeset,
};

impl PdfDocument {
    pub fn export(
        &self,
        reply: &DocumentReply,
        cancel: &CancellationToken,
        mut progress: impl FnMut(usize, usize),
    ) -> Result<Vec<u8>> {
        let total = self.pages.len();
        ensure!(
            reply.kind == "document" && reply.pages.len() == total,
            "訳文と元のPDFのページ数が一致しません。"
        );
        ensure!(!cancel.is_cancelled(), "PDFの書き出しを中止しました。");
        progress(0, total);
        let mut output = Document::load_mem(&self.original)?;
        let mut fonts = FontCache;
        let mut edited = false;
        for ((idx, page), (number, page_id)) in
            reply.pages.iter().enumerate().zip(output.get_pages())
        {
            ensure!(!cancel.is_cancelled(), "PDFの書き出しを中止しました。");
            edited |= apply_translation(
                &mut output,
                (number, page_id),
                &self.analysis[idx],
                page,
                &reply.target,
                &mut fonts,
                cancel,
            )?;
            progress(idx + 1, total);
        }
        ensure!(!cancel.is_cancelled(), "PDFの書き出しを中止しました。");
        if !edited {
            return Ok(self.original.as_ref().clone());
        }
        output.prune_objects();
        let mut bytes = Vec::new();
        output.save_to(&mut bytes)?;
        ensure!(bytes.starts_with(b"%PDF-"), "生成したPDFが無効です。");
        Ok(bytes)
    }
}

pub(super) fn has_translation(page: &DocumentPage) -> bool {
    page.blocks.iter().any(is_translated)
}

fn is_translated(block: &super::DocumentBlock) -> bool {
    !block.fixed
        && !block.translation.trim().is_empty()
        && block.translation.trim() != block.source.trim()
}

pub(super) fn apply_translation(
    output: &mut Document,
    (number, page_id): (u32, ObjectId),
    ir: &PageIr,
    page: &DocumentPage,
    language: &str,
    fonts: &mut FontCache,
    cancel: &CancellationToken,
) -> Result<bool> {
    if !has_translation(page) {
        return Ok(false);
    }
    let mut selection = Selection::default();
    let mut overlay = Overlay::new();
    let settings = PageSettings::from_wh(ir.width, ir.height)
        .ok_or_else(|| anyhow!("PDFのページサイズが無効です。"))?;
    let mut target = overlay.start_page_with(settings);
    let mut surface = target.surface();
    for (i, block) in page
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| is_translated(block))
    {
        ensure!(!cancel.is_cancelled(), "PDFの書き出しを中止しました。");
        let mut color = None;
        let mut found = false;
        let ink = if block.ink.is_empty() {
            std::slice::from_ref(&block.bounds)
        } else {
            &block.ink
        };
        let bounds = ink
            .iter()
            .copied()
            .reduce(super::DocumentRect::union)
            .unwrap();
        for run in &ir.runs {
            if run.bounds.right() < bounds.x
                || run.bounds.x > bounds.right()
                || run.bounds.bottom() < bounds.y
                || run.bounds.y > bounds.bottom()
            {
                continue;
            }
            let hit = selection.select(run, |g| {
                let (x, y) = g.center;
                ink.iter().any(|r| r.contains(x, y))
            });
            if hit {
                found = true;
                color.get_or_insert(run.color);
            }
        }
        ensure!(found, "{number}ページの原文の位置を照合できませんでした。");
        let fonts = fonts.select(
            &block.translation,
            language,
            &block.typography.clone().unwrap_or_default(),
        )?;
        let placement = typeset::fit(block, fit_bounds(ir, &page.blocks, i), &fonts, language)?;
        let measurer = fonts.measurer();
        let r = placement.bounds;
        let mut clip = PathBuilder::new();
        clip.push_rect(
            Rect::from_xywh(r.x, r.y, r.width, r.height)
                .ok_or_else(|| anyhow!("訳文の領域が無効です。"))?,
        );
        surface.push_clip_path(&clip.finish().unwrap(), &Default::default());
        let [red, green, blue, alpha] = color.unwrap();
        surface.set_fill(Some(Fill {
            paint: rgb::Color::new(red, green, blue).into(),
            opacity: NormalizedF32::new(alpha as f32 / 255.).unwrap(),
            rule: Default::default(),
        }));
        surface.push_transform(&Transform::from_scale(placement.horizontal, 1.));
        for (line_idx, line) in placement.lines.iter().enumerate() {
            let runs = measurer.runs(line);
            let start = if block.align.as_deref() == Some("right") {
                let line_width: f32 = runs.iter().map(|r| r.2).sum();
                r.right() - line_width * placement.size * placement.horizontal
            } else {
                r.x
            };
            let mut x = start / placement.horizontal;
            let y = placement.baseline + line_idx as f32 * placement.leading;
            for (font, text, width) in runs {
                surface.draw_text(
                    Point::from_xy(x, y),
                    font.krilla.clone(),
                    placement.size,
                    text,
                    false,
                    TextDirection::Auto,
                );
                x += width * placement.size;
            }
        }
        surface.pop();
        surface.pop();
    }
    surface.finish();
    target.finish();
    let bytes = overlay
        .finish()
        .map_err(|e| anyhow!("PDFに訳文を埋め込めませんでした。{e:?}"))?;
    redact::process_page(output, page_id, &mut Pass::Remove(&selection))?;
    merge(output, page_id, ir, &bytes)?;
    Ok(true)
}

fn merge(doc: &mut Document, page: ObjectId, ir: &PageIr, bytes: &[u8]) -> Result<()> {
    let mut overlay = Document::load_mem(bytes)?;
    overlay.renumber_objects_with(
        doc.max_id
            .checked_add(1)
            .context("PDFオブジェクトが多すぎます。")?,
    );
    let id = overlay.get_pages()[&1];
    let resources = redact::page_resources(&overlay, id)?;
    let stream = overlay.get_page_content_with_limit(id, 128 * 1024 * 1024)?;
    let form = overlay.add_object(Stream::new(
        dictionary! {
            "Type"=>"XObject","Subtype"=>"Form","FormType"=>1,
            "BBox"=>vec![0.into(),0.into(),ir.width.into(),ir.height.into()],"Resources"=>resources
        },
        stream,
    ));
    // Bring only the Form's dependencies into the original object graph.
    overlay.trailer = Dictionary::new();
    overlay.trailer.set("Root", form);
    overlay.prune_objects();
    doc.max_id = doc.max_id.max(overlay.max_id);
    doc.objects.extend(overlay.objects);
    let mut resources = redact::page_resources(doc, page)?;
    let mut xobjects = redact::resource_dict(doc, &resources, b"XObject")?;
    let name = redact::free_name(&xobjects, "MumoTr");
    xobjects.set(name.clone(), form);
    resources.set("XObject", xobjects);
    let map = ir.page_to_layout.inverse() * Affine::new([1., 0., 0., -1., 0., ir.height as f64]);
    let operands = map
        .as_coeffs()
        .into_iter()
        .map(|n| Object::Real(n as f32))
        .collect();
    let suffix = Content {
        operations: vec![
            Operation::new("Q", vec![]),
            Operation::new("q", vec![]),
            Operation::new("cm", operands),
            Operation::new("Do", vec![Object::Name(name)]),
            Operation::new("Q", vec![]),
        ],
    }
    .encode()?;
    // Isolate the overlay from graphics state left behind by the original contents.
    let mut contents = vec![Object::Reference(
        doc.add_object(Stream::new(Dictionary::new(), b"q".to_vec())),
    )];
    contents.extend(
        doc.get_page_contents(page)
            .into_iter()
            .map(Object::Reference),
    );
    contents.push(Object::Reference(
        doc.add_object(Stream::new(Dictionary::new(), suffix)),
    ));
    let dict = doc.get_dictionary_mut(page)?;
    dict.set("Contents", contents);
    dict.set("Resources", resources);
    Ok(())
}

pub fn save_pdf(path: &Path, bytes: &[u8]) -> Result<()> {
    ensure!(bytes.starts_with(b"%PDF-"), "PDFデータが無効です。");
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(bytes)?;
    file.as_file_mut().sync_all()?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}
