//! Native extraction, preview and translated PDF export. All page indices are zero-based.

mod export;
mod extract;
mod fonts;
mod layout;
mod preview;
mod redact;
mod translate;
mod types;
mod typeset;

pub use export::save_pdf;
pub use preview::PagePreview;
pub use translate::{translate, translate_passage};
pub use types::{DocumentBlock, DocumentPage, DocumentRect, DocumentReply, DocumentTypography};

use anyhow::{Result, anyhow, ensure};
use hayro::{PixmapSettings, RenderCache, hayro_syntax::Pdf};
use rayon::prelude::*;
use std::sync::{Arc, Mutex, OnceLock, mpsc};

pub struct PageBitmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

type RenderRequest = (usize, u32, mpsc::SyncSender<Result<PageBitmap>>);

pub(super) struct RenderPool {
    tx: mpsc::Sender<RenderRequest>,
}

impl RenderPool {
    fn new(pdf: Arc<Pdf>) -> Result<Arc<Self>> {
        let (tx, rx) = mpsc::channel::<RenderRequest>();
        let rx = Arc::new(Mutex::new(rx));
        let mut spawned = 0usize;
        for worker in 0..2 {
            let pdf = pdf.clone();
            let rx = rx.clone();
            if std::thread::Builder::new()
                .name(format!("mumo-pdf-render-{worker}"))
                .spawn(move || {
                    let mut cache = RenderCache::new();
                    let mut count = 0usize;
                    loop {
                        let req = {
                            let guard = rx.lock().unwrap_or_else(|e| e.into_inner());
                            guard.recv()
                        };
                        let Ok((page, width, reply)) = req else {
                            break;
                        };
                        let result = render_with_cache(&pdf, &cache, page, width);
                        count += 1;
                        if count >= 64 {
                            cache = RenderCache::new();
                            count = 0;
                        }
                        let _ = reply.send(result);
                    }
                })
                .is_ok()
            {
                spawned += 1;
            }
        }
        ensure!(spawned > 0, "PDFレンダーワーカーを起動できませんでした。");
        Ok(Arc::new(Self { tx }))
    }

    pub(super) fn render(&self, page: usize, width: u32) -> Result<PageBitmap> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx
            .send((page, width, reply_tx))
            .map_err(|_| anyhow!("PDFレンダーワーカーが停止しました。"))?;
        reply_rx
            .recv()
            .map_err(|_| anyhow!("PDFレンダーワーカーが応答しませんでした。"))?
    }
}

pub struct PdfDocument {
    original: Arc<Vec<u8>>,
    original_preview: OnceLock<Result<Arc<Pdf>, String>>,
    render_pool: OnceLock<Result<Arc<RenderPool>, String>>,
    preview_source: OnceLock<Result<preview::PreviewSource, String>>,
    pages: Vec<DocumentPage>,
    analysis: Vec<extract::PageIr>,
}

fn parse(bytes: Arc<Vec<u8>>) -> Result<Pdf> {
    Pdf::new(bytes).map_err(|error| anyhow!("PDFを読み込めませんでした。{error:?}"))
}

impl PdfDocument {
    pub fn open(bytes: Vec<u8>) -> Result<Self> {
        let original = Arc::new(bytes);
        let mut marked = lopdf::Document::load_mem(&original)?;
        ensure!(
            !marked.is_encrypted(),
            "パスワードで保護されたPDFは翻訳できません。"
        );
        let page_ids: Vec<_> = marked.get_pages().into_values().collect();
        ensure!(!page_ids.is_empty(), "PDFにページがありません。");
        for id in page_ids {
            redact::process_page(&mut marked, id, &mut redact::Pass::Mark)?;
        }
        let mut bytes = Vec::new();
        marked.save_to(&mut bytes)?;
        drop(marked);
        let pdf = parse(Arc::new(bytes))?;
        let analysis: Vec<_> = pdf
            .pages()
            .par_iter()
            .map(extract::read)
            .collect::<Result<_>>()?;
        let pages = analysis.iter().map(layout::blocks).collect();
        Ok(Self {
            original,
            original_preview: OnceLock::new(),
            render_pool: OnceLock::new(),
            preview_source: OnceLock::new(),
            pages,
            analysis,
        })
    }

    /// The unmodified input, suitable for saving after successful parsing.
    pub fn original_bytes(&self) -> &[u8] {
        &self.original
    }

    pub fn pages(&self) -> &[DocumentPage] {
        &self.pages
    }

    pub fn render_page(&self, page: usize, width: u32) -> Result<PageBitmap> {
        self.render_pool()?.render(page, width)
    }

    pub fn page_size(&self, page: usize) -> Option<(f32, f32)> {
        let p = self.analysis.get(page)?;
        let r = self.display_rect(
            page,
            DocumentRect {
                x: 0.,
                y: 0.,
                width: p.width,
                height: p.height,
            },
        )?;
        Some((r.width, r.height))
    }

    pub fn display_rect(&self, page: usize, rect: DocumentRect) -> Option<DocumentRect> {
        let p = self.analysis.get(page)?;
        let r = p
            .layout_to_display
            .transform_rect_bbox(hayro::kurbo::Rect::new(
                rect.x.into(),
                rect.y.into(),
                rect.right().into(),
                rect.bottom().into(),
            ));
        Some(DocumentRect {
            x: r.x0 as f32,
            y: r.y0 as f32,
            width: r.width() as f32,
            height: r.height() as f32,
        })
    }

    pub fn render_translated_page(
        &self,
        page: usize,
        width: u32,
        layout: &DocumentPage,
        target: &str,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> Result<PageBitmap> {
        self.prepare_translated_page(page, layout, target, cancel)?
            .render(width)
    }
    pub fn render_background(&self, page: usize, width: u32) -> Result<PageBitmap> {
        let data = self
            .analysis
            .get(page)
            .ok_or_else(|| anyhow!("ページが見つかりません。"))?;
        let mut doc = lopdf::Document::load_mem(&self.original)?;
        let id = doc.get_pages()[&(page as u32 + 1)];
        let mut selection = redact::Selection::default();
        for run in &data.runs {
            selection.select(run, |_| true);
        }
        redact::process_page(&mut doc, id, &mut redact::Pass::Remove(&selection))?;
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes)?;
        render(&parse(Arc::new(bytes))?, page, width)
    }
}

fn render_with_cache<'a>(
    pdf: &'a Pdf,
    cache: &RenderCache<'a>,
    index: usize,
    width: u32,
) -> Result<PageBitmap> {
    let page = pdf
        .pages()
        .get(index)
        .ok_or_else(|| anyhow!("ページが見つかりません。"))?;
    let (w, h) = page.render_dimensions();
    let scale = width as f32 / w;
    let height = (h * scale).floor();
    ensure!(
        (1..=16384).contains(&width)
            && (1.0..=16384.0).contains(&height)
            && width as f64 * height as f64 <= 32_000_000.0,
        "プレビューのサイズが範囲外です。"
    );
    let pixmap = hayro::render(
        page,
        cache,
        &fonts::interpret_settings(),
        &Default::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        },
    );
    Ok(PageBitmap {
        width: pixmap.width().into(),
        height: pixmap.height().into(),
        pixels: pixmap.take_rgba8(hayro::vello_cpu::peniko::ImageAlphaType::AlphaPremultiplied),
    })
}

fn render(pdf: &Pdf, index: usize, width: u32) -> Result<PageBitmap> {
    render_with_cache(pdf, &RenderCache::new(), index, width)
}

#[cfg(test)]
mod tests;
