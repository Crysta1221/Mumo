use anyhow::{Result, anyhow, ensure};
use hayro::hayro_syntax::Pdf;
use lopdf::{Dictionary, Document, Object, ObjectId, dictionary};
use std::{borrow::Cow, collections::HashSet, sync::Arc};
use tokio_util::sync::CancellationToken;

use super::{
    DocumentPage, PageBitmap, PdfDocument, RenderPool, export, extract, parse, redact, render,
};

enum PreviewKind {
    Original { pool: Arc<RenderPool>, index: usize },
    Translated { pdf: Arc<Pdf>, index: usize },
}

/// A page with its translation already typeset, ready to rasterize at different sizes.
pub struct PagePreview {
    kind: PreviewKind,
    byte_len: usize,
}

impl PagePreview {
    pub fn render(&self, width: u32) -> Result<PageBitmap> {
        match &self.kind {
            PreviewKind::Original { pool, index } => pool.render(*index, width),
            PreviewKind::Translated { pdf, index } => render(pdf, *index, width),
        }
    }

    pub fn encoded_len(&self) -> usize {
        self.byte_len
    }
}

pub(super) struct PreviewSource {
    document: Document,
    pages: Vec<ObjectId>,
}

impl PdfDocument {
    pub(super) fn original_preview(&self) -> Result<&Arc<Pdf>> {
        self.original_preview
            .get_or_init(|| {
                parse(self.original.clone())
                    .map(Arc::new)
                    .map_err(|e| e.to_string())
            })
            .as_ref()
            .map_err(|e| anyhow!("{e}"))
    }

    pub(super) fn render_pool(&self) -> Result<&Arc<RenderPool>> {
        self.render_pool
            .get_or_init(|| {
                let pdf = self.original_preview().map_err(|e| e.to_string())?.clone();
                RenderPool::new(pdf).map_err(|e| e.to_string())
            })
            .as_ref()
            .map_err(|e| anyhow!("{e}"))
    }

    pub fn render_page_preview(
        bytes: Vec<u8>,
        index: usize,
        width: u32,
        layout: &DocumentPage,
        target: &str,
        cancel: &CancellationToken,
    ) -> Result<PageBitmap> {
        ensure!(!cancel.is_cancelled(), "プレビューを中止しました。");
        if !export::has_translation(layout) {
            let pdf = parse(Arc::new(bytes))?;
            return render(&pdf, index, width);
        }
        let doc = Document::load_mem(&bytes)?;
        ensure!(
            !doc.is_encrypted(),
            "パスワードで保護されたPDFは翻訳できません。"
        );
        let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
        let page_id = *pages
            .get(index)
            .ok_or_else(|| anyhow!("ページが見つかりません。"))?;
        let page = PreviewPage::new(Cow::Owned(doc), page_id, index, cancel)?;
        let ir = page.analyze(cancel)?;
        page.translated(&ir, layout, target, cancel)?.render(width)
    }

    pub fn prepare_translated_page(
        &self,
        index: usize,
        layout: &DocumentPage,
        target: &str,
        cancel: &CancellationToken,
    ) -> Result<PagePreview> {
        let ir = self
            .analysis
            .get(index)
            .ok_or_else(|| anyhow!("ページが見つかりません。"))?;
        ensure!(!cancel.is_cancelled(), "プレビューを中止しました。");
        if !export::has_translation(layout) {
            return Ok(PagePreview {
                kind: PreviewKind::Original {
                    pool: self.render_pool()?.clone(),
                    index,
                },
                byte_len: 0,
            });
        }
        let source = self
            .preview_source
            .get_or_init(|| {
                let document = Document::load_mem(&self.original).map_err(|e| e.to_string())?;
                let pages = document.get_pages().into_values().collect();
                Ok(PreviewSource { document, pages })
            })
            .as_ref()
            .map_err(|e| anyhow!("{e}"))?;
        let page = *source
            .pages
            .get(index)
            .ok_or_else(|| anyhow!("ページが見つかりません。"))?;
        PreviewPage::new(Cow::Borrowed(&source.document), page, index, cancel)?
            .translated(ir, layout, target, cancel)
    }
}

/// Prefer a single-page graph, but preserve the full document when the catalog
/// contains state that cannot be copied safely to an isolated page.
struct PreviewPage {
    document: Document,
    id: ObjectId,
    number: u32,
    render_index: usize,
    isolated: bool,
}

impl PreviewPage {
    fn new(
        source: Cow<'_, Document>,
        id: ObjectId,
        index: usize,
        cancel: &CancellationToken,
    ) -> Result<Self> {
        let compact = isolate_page(&source, id, cancel).ok();
        ensure!(!cancel.is_cancelled(), "プレビューを中止しました。");
        let isolated = compact.is_some();
        Ok(Self {
            document: compact.unwrap_or_else(|| source.into_owned()),
            id,
            number: index as u32 + 1,
            render_index: if isolated { 0 } else { index },
            isolated,
        })
    }

    fn analyze(&self, cancel: &CancellationToken) -> Result<extract::PageIr> {
        let mut marked = self.document.clone();
        redact::process_page(&mut marked, self.id, &mut redact::Pass::Mark)?;
        ensure!(!cancel.is_cancelled(), "プレビューを中止しました。");
        let mut bytes = Vec::new();
        marked.save_to(&mut bytes)?;
        let pdf = parse(Arc::new(bytes))?;
        let page = pdf
            .pages()
            .get(self.render_index)
            .ok_or_else(|| anyhow!("ページが見つかりません。"))?;
        extract::read(page)
    }

    fn translated(
        mut self,
        ir: &extract::PageIr,
        layout: &DocumentPage,
        target: &str,
        cancel: &CancellationToken,
    ) -> Result<PagePreview> {
        ensure!(!cancel.is_cancelled(), "プレビューを中止しました。");
        export::apply_translation(
            &mut self.document,
            (self.number, self.id),
            ir,
            layout,
            target,
            cancel,
        )?;
        ensure!(!cancel.is_cancelled(), "プレビューを中止しました。");
        self.document.prune_objects();
        if self.isolated {
            self.document.renumber_objects();
        }
        let mut bytes = Vec::new();
        self.document.save_to(&mut bytes)?;
        let byte_len = bytes.len();
        Ok(PagePreview {
            kind: PreviewKind::Translated {
                pdf: Arc::new(parse(Arc::new(bytes))?),
                index: self.render_index,
            },
            byte_len,
        })
    }
}

fn isolate_page(
    source: &Document,
    page_id: ObjectId,
    cancel: &CancellationToken,
) -> Result<Document> {
    let catalog = source.catalog()?;
    // Catalog-wide rendering state may depend on other pages. Keep the full document for it.
    ensure!(
        [b"AcroForm".as_slice(), b"OCProperties", b"OutputIntents"]
            .iter()
            .all(|key| !catalog.has(key)),
        "Preview requires the document catalog"
    );

    let mut page = source.get_dictionary(page_id)?.clone();
    let mut seen = HashSet::from([page_id]);
    let mut node = source.get_dictionary(page_id)?;
    while let Ok(parent) = node.get(b"Parent") {
        let parent = parent.as_reference()?;
        ensure!(seen.insert(parent), "Circular PDF page tree");
        node = source.get_dictionary(parent)?;
        for key in [b"MediaBox".as_slice(), b"CropBox", b"Rotate", b"Resources"] {
            if !page.has(key)
                && let Ok(value) = node.get(key)
            {
                page.set(key, value.clone());
            }
        }
    }

    let mut output = Document::with_version(source.version.clone());
    // Reserve new IDs above the source graph, including references we are about to copy.
    output.max_id = source.max_id;
    let root_pages = output.add_object(dictionary! {
        "Type" => "Pages", "Count" => 1, "Kids" => vec![Object::Reference(page_id)]
    });
    page.set("Parent", root_pages);
    let root = output.add_object(dictionary! {"Type" => "Catalog", "Pages" => root_pages});
    output.trailer.set("Root", root);
    let mut pending = Vec::new();
    references(&page, &mut pending);
    output.set_object(page_id, page);
    while let Some(id) = pending.pop() {
        ensure!(!cancel.is_cancelled(), "プレビューを中止しました。");
        if output.objects.contains_key(&id) {
            continue;
        }
        let object = source
            .objects
            .get(&id)
            .ok_or_else(|| anyhow!("Missing PDF preview object"))?;
        if let Ok(dict) = object.as_dict() {
            let kind = dict.get(b"Type").and_then(Object::as_name);
            ensure!(
                !matches!(kind, Ok(b"Page" | b"Pages" | b"Catalog")),
                "Cross-page PDF reference"
            );
        }
        object_references(object, &mut pending);
        output.set_object(id, object.clone());
    }
    Ok(output)
}

fn references(dict: &Dictionary, result: &mut Vec<ObjectId>) {
    for (_, value) in dict.iter() {
        object_references(value, result);
    }
}

fn object_references(object: &Object, result: &mut Vec<ObjectId>) {
    match object {
        Object::Reference(id) => result.push(*id),
        Object::Array(values) => {
            for value in values {
                object_references(value, result);
            }
        }
        Object::Dictionary(dict) => references(dict, result),
        Object::Stream(stream) => references(&stream.dict, result),
        _ => {}
    }
}
