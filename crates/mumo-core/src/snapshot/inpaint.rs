//! Optional 2-stage ONNX image inpainting on `rten` for complex picture backdrops.
//!
//! When `%APPDATA%\Mumo\ocr\inpaint.onnx` (a LaMa / AOT-GAN style model taking
//! `[1, 3, H, W]` RGB + `[1, 1, H, W]` mask -> `[1, 3, H, W]` RGB) is installed,
//! Stage 1 renders immediately with fast pixel/pill fallback and Stage 2 upgrades
//! `Backdrop` in the background. The model is released when idle.

use std::path::Path;
#[cfg(windows)]
use std::{path::PathBuf, sync::Arc};

#[cfg(windows)]
use rten::{Model, RunOptions, ThreadPool};
#[cfg(windows)]
use rten_tensor::{AsView, Layout, NdTensor};

#[cfg(windows)]
use super::idle_cache::{IdleCache, MODEL_IDLE_TIMEOUT};
#[cfg(windows)]
use super::patch::{Backdrop, Patch};

pub(crate) const INPAINT_MODEL_FILE: &str = "inpaint.onnx";
#[cfg(windows)]
const MODEL_SIDE: usize = 512;

pub(crate) struct InpaintRuntime {
    #[cfg(windows)]
    cache: IdleCache<LoadedInpaint>,
}

#[cfg(windows)]
struct LoadedInpaint {
    path: PathBuf,
    model: Model,
    pool: Arc<ThreadPool>,
}

impl Default for InpaintRuntime {
    fn default() -> Self {
        Self {
            #[cfg(windows)]
            cache: IdleCache::new(MODEL_IDLE_TIMEOUT),
        }
    }
}

impl InpaintRuntime {
    pub(crate) fn is_available(ocr_dir: &Path) -> bool {
        std::fs::metadata(ocr_dir.join(INPAINT_MODEL_FILE))
            .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    }

    pub(crate) fn unload(&self) {
        #[cfg(windows)]
        self.cache.unload();
    }

    #[cfg(windows)]
    pub(crate) fn unload_if_idle(&self) {
        self.cache.unload_if_idle();
    }

    #[cfg(windows)]
    fn load(&self, ocr_dir: &Path) -> Option<Arc<LoadedInpaint>> {
        let path = ocr_dir.join(INPAINT_MODEL_FILE);
        super::models::with_ocr_fs_lock(|| {
            if !path.is_file() {
                return None;
            }
            self.cache
                .get_or_load(
                    |cached| cached.path == path,
                    || {
                        let model = Model::load_file(&path).map_err(|_| ())?;
                        Ok::<_, ()>(LoadedInpaint {
                            path: path.clone(),
                            model,
                            pool: Arc::new(ThreadPool::with_num_threads(2)),
                        })
                    },
                )
                .ok()
        })
    }

    /// Runs ONNX inpainting on a single picture patch and returns an upgraded premultiplied BGRA `Backdrop`.
    #[cfg(windows)]
    pub(crate) fn repair_patch(
        &self,
        ocr_dir: &Path,
        frame_bgra: &[u8],
        frame_w: i32,
        frame_h: i32,
        patch: &Patch,
        cancel: &tokio::sync::watch::Receiver<bool>,
    ) -> Option<Arc<Backdrop>> {
        if *cancel.borrow() || patch.w <= 0 || patch.h <= 0 || patch.backdrop.is_none() {
            return None;
        }
        let loaded = self.load(ocr_dir)?;
        if *cancel.borrow() {
            return None;
        }
        let model = &loaded.model;
        let (rx, ry, rw, rh) = padded_crop(patch, frame_w, frame_h);
        if rw <= 0 || rh <= 0 {
            return None;
        }

        // Build [1, 3, MODEL_SIDE, MODEL_SIDE] RGB input and [1, 1, MODEL_SIDE, MODEL_SIDE] mask.
        let mut rgb = vec![0.0f32; 3 * MODEL_SIDE * MODEL_SIDE];
        let mut mask = vec![0.0f32; MODEL_SIDE * MODEL_SIDE];
        let plane = MODEL_SIDE * MODEL_SIDE;

        let fg_r = (patch.fg & 0xFF) as i32;
        let fg_g = ((patch.fg >> 8) & 0xFF) as i32;
        let fg_b = ((patch.fg >> 16) & 0xFF) as i32;
        let src_bounds =
            patch
                .source_bounds
                .unwrap_or([patch.x, patch.y, patch.x + patch.w, patch.y + patch.h]);

        for my in 0..MODEL_SIDE {
            let sy = ry + ((my as f32 + 0.5) * rh as f32 / MODEL_SIDE as f32) as i32;
            let sy = sy.clamp(0, frame_h - 1);
            for mx in 0..MODEL_SIDE {
                let sx = rx + ((mx as f32 + 0.5) * rw as f32 / MODEL_SIDE as f32) as i32;
                let sx = sx.clamp(0, frame_w - 1);
                let idx = ((sy * frame_w + sx) * 4) as usize;
                let b = frame_bgra[idx];
                let g = frame_bgra[idx + 1];
                let r = frame_bgra[idx + 2];
                let pos = my * MODEL_SIDE + mx;
                rgb[pos] = r as f32 / 255.0;
                rgb[plane + pos] = g as f32 / 255.0;
                rgb[2 * plane + pos] = b as f32 / 255.0;

                if sx >= src_bounds[0] - 2
                    && sx < src_bounds[2] + 2
                    && sy >= src_bounds[1] - 2
                    && sy < src_bounds[3] + 2
                {
                    let dr = i32::from(r) - fg_r;
                    let dg = i32::from(g) - fg_g;
                    let db = i32::from(b) - fg_b;
                    // Mark pixels near the detected glyph foreground color (plus 1px dilation below).
                    if dr * dr + dg * dg + db * db <= 95 * 95 {
                        mask[pos] = 1.0;
                    }
                }
            }
        }

        // Dilate mask by 2px so anti-aliased glyph edges are cleanly removed.
        let dilated = dilate_mask(&mask, MODEL_SIDE, MODEL_SIDE, 2);
        if *cancel.borrow() {
            return None;
        }

        let input_ids = model.input_ids();
        let output_ids = model.output_ids();
        if input_ids.len() < 2 || output_ids.is_empty() {
            return None;
        }
        let img_tensor = NdTensor::from_data([1, 3, MODEL_SIDE, MODEL_SIDE], rgb);
        let mask_tensor = NdTensor::from_data([1, 1, MODEL_SIDE, MODEL_SIDE], dilated);

        let opts = RunOptions::default().with_thread_pool(Some(loaded.pool.clone()));
        let outputs = model
            .run(
                vec![
                    (input_ids[0], img_tensor.into()),
                    (input_ids[1], mask_tensor.into()),
                ],
                &[output_ids[0]],
                Some(opts),
            )
            .ok()?;
        self.cache.touch(&loaded);
        let out: NdTensor<f32, 4> = outputs.into_iter().next()?.try_into().ok()?;
        if out.shape() != [1, 3, MODEL_SIDE, MODEL_SIDE] {
            return None;
        }
        let scale_255 = out.iter().copied().fold(0.0f32, f32::max) <= 1.5;

        // Sample back to the exact patch dimensions `(patch.w, patch.h)` as premultiplied BGRA.
        let mut bgra = vec![0u8; (patch.w * patch.h * 4) as usize];
        for py in 0..patch.h {
            let fy = ((patch.y + py - ry) as f32 / rh as f32 * MODEL_SIDE as f32)
                .clamp(0.0, (MODEL_SIDE - 1) as f32) as usize;
            for px in 0..patch.w {
                let fx = ((patch.x + px - rx) as f32 / rw as f32 * MODEL_SIDE as f32)
                    .clamp(0.0, (MODEL_SIDE - 1) as f32) as usize;
                let mut r = out[[0, 0, fy, fx]];
                let mut g = out[[0, 1, fy, fx]];
                let mut b = out[[0, 2, fy, fx]];
                if scale_255 {
                    r *= 255.0;
                    g *= 255.0;
                    b *= 255.0;
                }
                let dst = ((py * patch.w + px) * 4) as usize;
                bgra[dst] = b.clamp(0.0, 255.0).round() as u8;
                bgra[dst + 1] = g.clamp(0.0, 255.0).round() as u8;
                bgra[dst + 2] = r.clamp(0.0, 255.0).round() as u8;
                bgra[dst + 3] = 255;
            }
        }
        Some(Arc::new(Backdrop {
            w: patch.w,
            h: patch.h,
            bgra,
        }))
    }
}

#[cfg(windows)]
fn padded_crop(patch: &Patch, frame_w: i32, frame_h: i32) -> (i32, i32, i32, i32) {
    let pad = (patch.w.max(patch.h) / 3).clamp(16, 64);
    let x0 = (patch.x - pad).max(0);
    let y0 = (patch.y - pad).max(0);
    let x1 = (patch.x + patch.w + pad).min(frame_w);
    let y1 = (patch.y + patch.h + pad).min(frame_h);
    (x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
}

#[cfg(windows)]
fn dilate_mask(mask: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        let y0 = y.saturating_sub(radius);
        let y1 = (y + radius + 1).min(h);
        for x in 0..w {
            if mask[y * w + x] > 0.5 {
                let x0 = x.saturating_sub(radius);
                let x1 = (x + radius + 1).min(w);
                for yy in y0..y1 {
                    let row = yy * w;
                    for xx in x0..x1 {
                        out[row + xx] = 1.0;
                    }
                }
            }
        }
    }
    out
}
