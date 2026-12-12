use gpui_kit::{App, Context, RenderImage, Window};
use image::{Frame, RgbaImage};
use mumo_core::document::{PageBitmap, PagePreview};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};
use tokio_util::sync::CancellationToken;

use super::DocumentView;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) struct Key {
    pub page: usize,
    pub width: u32,
    pub translated: bool,
    pub revision: u64,
    pub thumbnail: bool,
}

const PREPARED_PAGE_BUDGET: usize = 16 * 1024 * 1024;
const READY_IMAGE_BUDGET: usize = 64 * 1024 * 1024;
const READY_IMAGE_COUNT: usize = 64;
const PREPARED_PAGE_COUNT: usize = 3;

fn render_jobs() -> usize {
    static JOBS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *JOBS.get_or_init(|| {
        std::thread::available_parallelism().map_or(3, |n| n.get().clamp(2, 6))
    })
}

#[derive(Default)]
pub(super) struct Images {
    ready: VecDeque<(Key, Arc<RenderImage>, usize)>,
    pending: HashMap<Key, CancellationToken>,
    errors: HashMap<Key, String>,
    memory: usize,
    prepared: VecDeque<((usize, u64), Arc<PagePreview>)>,
}

impl Drop for Images {
    fn drop(&mut self) {
        for t in self.pending.values() {
            t.cancel();
        }
    }
}

impl Images {
    pub(super) fn keep_stage(&mut self, mut wanted: impl FnMut(Key) -> bool) {
        for (&key, token) in &self.pending {
            if !key.thumbnail && !wanted(key) {
                token.cancel();
            }
        }
        self.errors.retain(|&key, _| key.thumbnail || wanted(key));
    }

    pub(super) fn retry(&mut self, key: Key) {
        self.errors.remove(&key);
    }

    pub fn clear_page(&mut self, page: usize, cx: &mut App) {
        for (k, t) in &self.pending {
            if k.translated && k.page == page {
                t.cancel();
            }
        }
        self.prepared.retain(|((index, _), _)| *index != page);
        self.errors.retain(|k, _| !k.translated || k.page != page);
        let mut idx = 0;
        while idx < self.ready.len() {
            if self.ready[idx].0.translated && self.ready[idx].0.page == page {
                if let Some((_, image, len)) = self.ready.remove(idx) {
                    self.memory -= len;
                    cx.drop_image(image, None);
                }
            } else {
                idx += 1;
            }
        }
    }

    pub fn clear_all(&mut self, window: &mut Window, cx: &mut App) {
        for t in self.pending.values() {
            t.cancel();
        }
        self.pending.clear();
        self.prepared.clear();
        self.errors.clear();
        for (_, image, _) in self.ready.drain(..) {
            cx.drop_image(image, Some(window));
        }
        self.memory = 0;
    }

    fn put(
        &mut self,
        key: Key,
        image: Arc<RenderImage>,
        len: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        while self.memory + len > READY_IMAGE_BUDGET || self.ready.len() >= READY_IMAGE_COUNT {
            let Some((_, old_image, old)) = self.ready.pop_front() else {
                break;
            };
            self.memory -= old;
            cx.drop_image(old_image, Some(window));
        }
        self.memory += len;
        self.ready.push_back((key, image, len));
    }

    fn store_prepared(&mut self, key: Key, preview: Arc<PagePreview>) {
        let size = preview.encoded_len();
        if size > PREPARED_PAGE_BUDGET {
            return;
        }
        self.prepared
            .retain(|(stored, _)| *stored != (key.page, key.revision));
        while self.prepared.len() >= PREPARED_PAGE_COUNT
            || self
                .prepared
                .iter()
                .map(|(_, page)| page.encoded_len())
                .sum::<usize>()
                + size
                > PREPARED_PAGE_BUDGET
        {
            self.prepared.pop_front();
        }
        self.prepared.push_back(((key.page, key.revision), preview));
    }
}

impl DocumentView {
    pub(super) fn bitmap(
        &mut self,
        key: Key,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Result<Arc<RenderImage>, String>> {
        if let Some(index) = self.images.ready.iter().position(|(k, _, _)| *k == key) {
            let entry = self.images.ready.remove(index)?;
            let img = entry.1.clone();
            self.images.ready.push_back(entry);
            return Some(Ok(img));
        }
        if let Some(msg) = self.images.errors.get(&key) {
            return Some(Err(msg.clone()));
        }
        let fallback = self
            .images
            .ready
            .iter()
            .filter(|(old, _, _)| {
                old.page == key.page
                    && old.translated == key.translated
                    && old.revision == key.revision
            })
            .min_by_key(|(old, _, _)| old.width.abs_diff(key.width))
            .map(|(_, image, _)| Ok(image.clone()));
        let thumb_limit = if self.images.pending.keys().any(|k| !k.thumbnail) {
            1
        } else {
            2
        };
        let active_thumbs = self.images.pending.keys().filter(|k| k.thumbnail).count();
        if self.images.pending.contains_key(&key)
            || self.images.pending.len() >= render_jobs()
            || key.thumbnail && active_thumbs >= thumb_limit
        {
            return fallback;
        }
        let token = CancellationToken::new();
        self.images.pending.insert(key, token.clone());
        let pdf = self.pdf.clone();
        let prepared = self.images.prepared.iter().find_map(|(stored, preview)| {
            (key.translated && *stored == (key.page, key.revision)).then(|| preview.clone())
        });
        let text = (key.translated && prepared.is_none()).then(|| {
            (
                self.reply.pages[key.page].clone(),
                self.reply.target.clone(),
            )
        });
        let task = self.runtime.spawn_blocking(move || {
            if token.is_cancelled() {
                return Err(ui_text!("pdf.bitmap.done").to_owned());
            }
            let prepared = match text {
                Some((layout, target)) => Some(Arc::new(
                    pdf.prepare_translated_page(key.page, &layout, &target, &token)
                        .map_err(|e| e.to_string())?,
                )),
                None => prepared,
            };
            if token.is_cancelled() {
                return Err(ui_text!("pdf.bitmap.done").to_owned());
            }
            let bitmap = match &prepared {
                Some(preview) => preview.render(key.width),
                None => pdf.render_page(key.page, key.width),
            };
            let (image, len) = bitmap_image(bitmap.map_err(|e| e.to_string())?)?;
            Ok((image, len, prepared))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|s| s);
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(token) = this.images.pending.remove(&key) else {
                    return;
                };
                if token.is_cancelled() {
                    if let Ok((_, _, Some(preview))) = result
                        && key.translated
                        && this.revision.get(key.page).copied() == Some(key.revision)
                    {
                        this.images.store_prepared(key, preview);
                    }
                    cx.notify();
                    return;
                }
                match result {
                    Ok((image, len, prepared)) => {
                        if let Some(preview) = prepared {
                            this.images.store_prepared(key, preview);
                        }
                        this.images.put(key, image, len, window, cx);
                    }
                    Err(e) => {
                        this.images.errors.insert(key, e.clone());
                        this.show_toast(e, crate::components::ToastTone::Error, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        fallback
    }
}

pub(crate) fn bitmap_image(bitmap: PageBitmap) -> Result<(Arc<RenderImage>, usize), String> {
    let PageBitmap {
        width,
        height,
        mut pixels,
    } = bitmap;
    let len = pixels.len();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let rgba = RgbaImage::from_raw(width, height, pixels)
        .ok_or(ui_text!("pdf.bitmap_image.page_image_disabled"))?;
    Ok((Arc::new(RenderImage::new(vec![Frame::new(rgba)])), len))
}
