//! PP-OCRv6 small CPU inference (DB detection + CTC recognition) and optional
//! PP-OCRv5 language pack fallback, plus paragraph grouping and reading order.
//!
//! All models are loaded on demand from `%APPDATA%\Mumo\ocr\` using `rten::Model::load_file`
//! and automatically unloaded after 60 seconds of inactivity to reclaim ~80 MB of RAM.

use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Once};

#[cfg(windows)]
use rayon::prelude::*;
#[cfg(windows)]
use rten::{Model, RunOptions, ThreadPool};
#[cfg(windows)]
use rten_tensor::NdTensor;

use super::idle_cache::{IdleCache, MODEL_IDLE_TIMEOUT};
use super::models::{BaseOcrPaths, base_paths_in, installed_pack_paths_in};
#[cfg(windows)]
use super::patch;
use super::patch::{FontFamily, Glyphs, TextAlign};

mod paragraphs;
pub(crate) use paragraphs::paragraphs;
#[cfg(windows)]
use paragraphs::reading_order;

#[cfg(windows)]
const MAX_DET_SIDE: usize = 1600;
#[cfg(windows)]
const PAD: usize = 16;
#[cfg(windows)]
const DET_THRESH: f32 = 0.3;
#[cfg(windows)]
const BOX_THRESH: f32 = 0.5;
#[cfg(windows)]
const UNCLIP_RATIO: f32 = 1.6;
#[cfg_attr(not(windows), allow(dead_code))]
const REC_HEIGHT: usize = 48;
#[cfg_attr(not(windows), allow(dead_code))]
const REC_MIN_WIDTH: usize = 160;
#[cfg_attr(not(windows), allow(dead_code))]
const REC_MAX_WIDTH: usize = 3200;
#[cfg(any(windows, test))]
const TEXT_SCORE: f32 = 0.5;
#[cfg_attr(not(windows), allow(dead_code))]
const SURE_SCORE: f32 = 0.93;
#[cfg(any(windows, test))]
const OTHER_SCORE: f32 = 0.8;
#[cfg_attr(not(windows), allow(dead_code))]
const PICTURE_TEXT_SCORE: f32 = 0.8;
#[cfg_attr(not(windows), allow(dead_code))]
const ROOMY_SCORE: f32 = 0.97;
const OCR_CANCELLED: &str = "翻訳をキャンセルしました。";

fn check_cancelled(cancel: &tokio::sync::watch::Receiver<bool>) -> Result<(), String> {
    if *cancel.borrow() {
        Err(OCR_CANCELLED.to_string())
    } else {
        Ok(())
    }
}

/// Script covered by an optional PaddleOCR PP-OCRv5 recognition pack.
#[derive(Debug)]
pub(crate) struct Script {
    pub(crate) id: &'static str,
    #[cfg(any(windows, test))]
    letters: &'static [(char, char)],
    #[cfg(windows)]
    pub(crate) right_to_left: bool,
}

pub(crate) static SCRIPTS: [Script; 7] = [
    Script {
        id: "korean",
        #[cfg(any(windows, test))]
        letters: &[('\u{AC00}', '\u{D7A3}')],
        #[cfg(windows)]
        right_to_left: false,
    },
    Script {
        id: "cyrillic",
        #[cfg(any(windows, test))]
        letters: &[('\u{0400}', '\u{04FF}')],
        #[cfg(windows)]
        right_to_left: false,
    },
    Script {
        id: "arabic",
        #[cfg(any(windows, test))]
        letters: &[
            ('\u{0600}', '\u{06FF}'),
            ('\u{0750}', '\u{077F}'),
            ('\u{FB50}', '\u{FDFF}'),
            ('\u{FE70}', '\u{FEFF}'),
        ],
        #[cfg(windows)]
        right_to_left: true,
    },
    Script {
        id: "th",
        #[cfg(any(windows, test))]
        letters: &[('\u{0E00}', '\u{0E7F}')],
        #[cfg(windows)]
        right_to_left: false,
    },
    Script {
        id: "devanagari",
        #[cfg(any(windows, test))]
        letters: &[('\u{0900}', '\u{097F}')],
        #[cfg(windows)]
        right_to_left: false,
    },
    Script {
        id: "ta",
        #[cfg(any(windows, test))]
        letters: &[('\u{0B80}', '\u{0BFF}')],
        #[cfg(windows)]
        right_to_left: false,
    },
    Script {
        id: "te",
        #[cfg(any(windows, test))]
        letters: &[('\u{0C00}', '\u{0C7F}')],
        #[cfg(windows)]
        right_to_left: false,
    },
];

#[cfg(any(windows, test))]
impl Script {
    pub(crate) fn has(&self, c: char) -> bool {
        self.letters
            .iter()
            .any(|&(first, last)| (first..=last).contains(&c))
    }

    /// True when the fallback reading genuinely belongs to this script rather than guessing
    /// at another script.
    pub(crate) fn wrote(&self, text: &str, score: f32) -> bool {
        let ours = text.chars().filter(|&c| self.has(c)).count();
        let letters = text.chars().filter(|c| c.is_alphabetic()).count();
        ours > 0 && (score >= OTHER_SCORE || (score >= TEXT_SCORE && ours * 2 >= letters))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    pub(crate) glyphs: Glyphs,
    pub(crate) text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Block {
    pub(crate) glyphs: Glyphs,
    pub(crate) lines: i32,
    pub(crate) line_spacing: Option<f32>,
    pub(crate) em: f32,
    pub(crate) weight: u16,
    pub(crate) family: FontFamily,
    pub(crate) italic: bool,
    pub(crate) align: TextAlign,
    pub(crate) text: String,
}

/// Borrowed BGRA buffer with virtual border padding, normalizing channels on demand to
/// `[-1.0, 1.0]` as expected by PP-OCR ONNX models without copying the full capture frame.
#[cfg(any(windows, test))]
struct BgraPadded<'a> {
    bgra: &'a [u8],
    src_w: usize,
    src_h: usize,
    pad: usize,
    fill: [f32; 3],
    w: usize,
    #[cfg(windows)]
    h: usize,
}

#[cfg(any(windows, test))]
impl<'a> BgraPadded<'a> {
    fn from_bgra_padded(bgra: &'a [u8], w: usize, h: usize, pad: usize) -> Self {
        let fill = if bgra.len() >= 3 {
            [bgra[0], bgra[1], bgra[2]].map(norm)
        } else {
            [0.0; 3]
        };
        Self {
            bgra,
            src_w: w,
            src_h: h,
            pad,
            fill,
            w: w + pad * 2,
            #[cfg(windows)]
            h: h + pad * 2,
        }
    }

    #[inline]
    fn pixel(&self, x: usize, y: usize, c: usize) -> f32 {
        let Some(sx) = x.checked_sub(self.pad) else {
            return self.fill[c];
        };
        let Some(sy) = y.checked_sub(self.pad) else {
            return self.fill[c];
        };
        if sx >= self.src_w || sy >= self.src_h {
            return self.fill[c];
        }
        norm(self.bgra[(sy * self.src_w + sx) * 4 + c])
    }

    fn sample_chw(
        &self,
        (x0, y0, sw, sh): (usize, usize, usize, usize),
        dw: usize,
        dh: usize,
        stride: usize,
    ) -> Vec<f32> {
        let mut out = vec![0f32; 3 * dh * stride];
        if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
            return out;
        }
        let (fx, fy) = (sw as f32 / dw as f32, sh as f32 / dh as f32);
        if fx > 1.5 || fy > 1.5 {
            for dy in 0..dh {
                let sy0 = dy as f32 * fy;
                let sy1 = (dy + 1) as f32 * fy;
                let iy0 = (sy0.floor() as usize).min(sh - 1);
                let iy1 = (sy1.ceil() as usize).clamp(iy0 + 1, sh);
                for dx in 0..dw {
                    let sx0 = dx as f32 * fx;
                    let sx1 = (dx + 1) as f32 * fx;
                    let ix0 = (sx0.floor() as usize).min(sw - 1);
                    let ix1 = (sx1.ceil() as usize).clamp(ix0 + 1, sw);
                    let mut sum = [0f32; 3];
                    let mut weight_sum = 0f32;
                    for iy in iy0..iy1 {
                        let wy = (sy1.min((iy + 1) as f32) - sy0.max(iy as f32)).max(0.0);
                        for ix in ix0..ix1 {
                            let wx = (sx1.min((ix + 1) as f32) - sx0.max(ix as f32)).max(0.0);
                            let w = wx * wy;
                            for (c, acc) in sum.iter_mut().enumerate() {
                                *acc += self.pixel(x0 + ix, y0 + iy, c) * w;
                            }
                            weight_sum += w;
                        }
                    }
                    let inv = if weight_sum > 0.0 {
                        1.0 / weight_sum
                    } else {
                        0.0
                    };
                    for (c, acc) in sum.iter().enumerate() {
                        out[(c * dh + dy) * stride + dx] = *acc * inv;
                    }
                }
            }
            return out;
        }
        for dy in 0..dh {
            let sy = ((dy as f32 + 0.5) * fy - 0.5).clamp(0.0, (sh - 1) as f32);
            let (iy, ty) = (sy as usize, sy.fract());
            let iy1 = (iy + 1).min(sh - 1);
            for dx in 0..dw {
                let sx = ((dx as f32 + 0.5) * fx - 0.5).clamp(0.0, (sw - 1) as f32);
                let (ix, tx) = (sx as usize, sx.fract());
                let ix1 = (ix + 1).min(sw - 1);
                for c in 0..3 {
                    let at = |x: usize, y: usize| self.pixel(x0 + x, y0 + y, c);
                    let top = at(ix, iy) * (1.0 - tx) + at(ix1, iy) * tx;
                    let bot = at(ix, iy1) * (1.0 - tx) + at(ix1, iy1) * tx;
                    out[(c * dh + dy) * stride + dx] = top * (1.0 - ty) + bot * ty;
                }
            }
        }
        out
    }
}

#[cfg(any(windows, test))]
fn norm(v: u8) -> f32 {
    v as f32 / 127.5 - 1.0
}

#[cfg_attr(not(windows), allow(dead_code))]
fn dictionary(lines: &str) -> Vec<String> {
    let mut chars = vec![String::new()]; // class 0 is the CTC blank
    chars.extend(lines.lines().filter(|s| !s.is_empty()).map(str::to_string));
    chars.push(" ".to_string());
    chars
}

/// Disables Windows 11 EcoQoS throttling for the current process so CPU inference runs on
/// performance cores at full speed.
pub(crate) fn disable_eco_qos() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::System::Threading::{
                GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
                ProcessPowerThrottling, SetProcessInformation,
            };
            let full_speed = PROCESS_POWER_THROTTLING_STATE {
                Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
                StateMask: 0,
            };
            let _ = SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                &full_speed as *const _ as *const _,
                size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            );
        }
    });
}

/// Counts performance CPU cores (highest `EfficiencyClass`) on Windows, falling back to logical
/// parallelism on non-hybrid CPUs or other platforms.
pub(crate) fn performance_cores() -> usize {
    let fallback = || std::thread::available_parallelism().map_or(1, |n| n.get());
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::SystemInformation::{
            GetLogicalProcessorInformationEx, RelationProcessorCore,
            SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
        };
        let mut bytes = 0u32;
        let _ = GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut bytes);
        if bytes == 0 {
            return fallback();
        }
        let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
        let start = buffer.as_mut_ptr() as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX;
        if GetLogicalProcessorInformationEx(RelationProcessorCore, Some(start), &mut bytes).is_err()
        {
            return fallback();
        }
        let mut classes = Vec::new();
        let mut offset = 0;
        while offset < bytes as usize {
            let info = &*((start as *const u8).add(offset)
                as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX);
            classes.push(info.Anonymous.Processor.EfficiencyClass);
            offset += info.Size as usize;
        }
        let best = classes.iter().copied().max().unwrap_or(0);
        let count = classes.iter().filter(|&&class| class == best).count();
        if count > 0 { count } else { fallback() }
    }
    #[cfg(not(windows))]
    {
        fallback()
    }
}

#[cfg(windows)]
struct OcrEngine {
    det: Model,
    rec: Model,
    chars: Vec<String>,
    others: Vec<(&'static Script, Model, Vec<String>)>,
    last: AtomicUsize,
    pool: Arc<ThreadPool>,
    threads: usize,
}

#[cfg(not(windows))]
struct OcrEngine {
    threads: usize,
    pack_ids: Vec<&'static str>,
}

#[cfg(windows)]
impl OcrEngine {
    fn load(
        base: &BaseOcrPaths,
        threads: usize,
        others: &[(&'static Script, PathBuf, PathBuf)],
    ) -> Result<Self, String> {
        let det = Model::load_file(&base.det).map_err(|e| e.to_string())?;
        let rec = Model::load_file(&base.rec).map_err(|e| e.to_string())?;
        let dict_raw = std::fs::read_to_string(&base.dict).map_err(|e| e.to_string())?;
        let chars = dictionary(&dict_raw);
        let loaded_others = others
            .iter()
            .map(|(script, onnx_path, dict_path)| {
                let model = Model::load_file(onnx_path).map_err(|e| e.to_string())?;
                let dict = std::fs::read_to_string(dict_path).map_err(|e| e.to_string())?;
                Ok((*script, model, dictionary(&dict)))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let pool = Arc::new(ThreadPool::with_num_threads(threads));
        Ok(Self {
            det,
            rec,
            chars,
            others: loaded_others,
            last: AtomicUsize::new(0),
            pool,
            threads,
        })
    }

    fn matches(&self, threads: usize, others: &[(&'static Script, PathBuf, PathBuf)]) -> bool {
        self.threads == threads
            && self
                .others
                .iter()
                .map(|o| o.0.id)
                .eq(others.iter().map(|o| o.0.id))
    }

    fn run_options(&self) -> Option<RunOptions> {
        Some(RunOptions::default().with_thread_pool(Some(self.pool.clone())))
    }

    fn read(
        &self,
        bgra: &[u8],
        w: usize,
        h: usize,
        cancel: &tokio::sync::watch::Receiver<bool>,
    ) -> Result<Vec<Line>, String> {
        check_cancelled(cancel)?;
        if w == 0 || h == 0 || bgra.len() < w * h * 4 {
            return Ok(Vec::new());
        }
        let img = BgraPadded::from_bgra_padded(bgra, w, h, PAD);
        let (pad, boxes) = (PAD as i32, self.detect(&img)?);
        check_cancelled(cancel)?;
        let read_box = |rect: (usize, usize, usize, usize)| -> Result<Vec<Line>, String> {
            check_cancelled(cancel)?;
            let Some((line, words)) = self.read_line(bgra, &img, (w, h), rect, cancel)? else {
                return Ok(Vec::new());
            };
            let (x, y, bw, bh) = rect;
            let (left, top) = (x as i32 - pad, y as i32 - pad);
            let mut cuts: Vec<i32> =
                patch::split_at_gaps(bgra, w, h, (left, top, bw as i32, bh as i32), &line.text)
                    .iter()
                    .skip(1)
                    .map(|piece| piece.0)
                    .collect();
            if !line.glyphs.icon {
                cuts.extend(
                    wide_gaps(&words)
                        .into_iter()
                        .map(|share| left + (share * bw as f32) as i32),
                );
            }
            cuts.retain(|&cut| cut > left && cut < left + bw as i32);
            cuts.sort_unstable();
            cuts.dedup_by(|later, kept| (*later - *kept) * 2 < bh as i32);
            if cuts.is_empty() {
                return Ok(vec![line]);
            }
            let edges: Vec<i32> = std::iter::once(left)
                .chain(cuts)
                .chain(std::iter::once(left + bw as i32))
                .collect();
            let pieces = edges
                .windows(2)
                .map(|e| (e[0], top, e[1] - e[0], bh as i32));
            let mut out = Vec::new();
            for (px, py, pw, ph) in pieces {
                check_cancelled(cancel)?;
                let Some((piece, _)) = self.read_line(
                    bgra,
                    &img,
                    (w, h),
                    (
                        (px + pad) as usize,
                        (py + pad) as usize,
                        pw as usize,
                        ph as usize,
                    ),
                    cancel,
                )?
                else {
                    // Keep the whole reading if splitting would drop part of it.
                    return Ok(vec![line]);
                };
                out.push(piece);
            }
            Ok(out)
        };
        let lines: Vec<Vec<Line>> = self.pool.run(|| {
            boxes
                .par_iter()
                .map(|&rect| read_box(rect))
                .collect::<Result<_, _>>()
        })?;
        let mut lines: Vec<Line> = lines.into_iter().flatten().collect();
        reading_order(&mut lines);
        Ok(lines)
    }

    fn read_line(
        &self,
        bgra: &[u8],
        img: &BgraPadded<'_>,
        (w, h): (usize, usize),
        rect: (usize, usize, usize, usize),
        cancel: &tokio::sync::watch::Receiver<bool>,
    ) -> Result<Option<(Line, Words)>, String> {
        check_cancelled(cancel)?;
        let (x, y, bw, bh) = rect;
        let in_frame = (
            x as i32 - PAD as i32,
            y as i32 - PAD as i32,
            bw as i32,
            bh as i32,
        );
        let Some(ink) = patch::glyphs(bgra, w, h, in_frame, None) else {
            return Ok(None);
        };
        let margin = (ink.h / 2).max(0) as usize;
        let top = ((ink.y + PAD as i32).max(0) as usize)
            .saturating_sub(margin)
            .max(y);
        let bottom = ((ink.y + ink.h + PAD as i32).max(0) as usize + margin).min(y + bh);
        let RecognizedText {
            text,
            confidence: score,
            words,
        } = self.recognize(img, (x, top, bw, bottom.saturating_sub(top)), cancel)?;
        if text.trim().is_empty() || ink.picture && score < PICTURE_TEXT_SCORE {
            return Ok(None);
        }
        let glyphs = patch::glyphs(bgra, w, h, in_frame, Some(&text)).unwrap_or(ink);
        Ok(Some((
            Line {
                glyphs,
                text: without_icon(text, glyphs.icon),
            },
            words,
        )))
    }

    fn detect(&self, img: &BgraPadded<'_>) -> Result<Vec<(usize, usize, usize, usize)>, String> {
        let ratio = (MAX_DET_SIDE as f32 / img.w.max(img.h) as f32).min(1.0);
        let round32 = |v: usize| (((v as f32 * ratio) / 32.0).round() as usize).max(1) * 32;
        let (dw, dh) = (round32(img.w), round32(img.h));
        let input = NdTensor::from_data(
            [1, 3, dh, dw],
            img.sample_chw((0, 0, img.w, img.h), dw, dh, dw),
        );
        let out = self
            .det
            .run_one(input.into(), self.run_options())
            .map_err(|e| e.to_string())?;
        let (shape, prob) = out.into_shape_vec::<f32, 4>().map_err(|e| e.to_string())?;
        let (mh, mw) = (shape[2], shape[3]);
        let (sx, sy) = (img.w as f32 / mw as f32, img.h as f32 / mh as f32);
        let mut boxes: Vec<_> = text_boxes(&prob, mw, mh)
            .into_iter()
            .map(|(x, y, bw, bh)| {
                let x0 = (x * sx).max(0.0) as usize;
                let y0 = (y * sy).max(0.0) as usize;
                let x1 = ((x + bw) * sx).ceil().min(img.w as f32) as usize;
                let y1 = ((y + bh) * sy).ceil().min(img.h as f32) as usize;
                (x0, y0, x1 - x0, y1 - y0)
            })
            .filter(|&(_, _, bw, bh)| bw > 3 && bh > 3)
            .collect();
        boxes.sort_by_key(|&(x, y, _, _)| (y, x));
        Ok(boxes)
    }

    fn recognize(
        &self,
        img: &BgraPadded<'_>,
        rect: (usize, usize, usize, usize),
        cancel: &tokio::sync::watch::Receiver<bool>,
    ) -> Result<RecognizedText, String> {
        check_cancelled(cancel)?;
        let (x, y, bw, bh) = rect;
        if bw == 0 || bh == 0 {
            return Ok(RecognizedText::empty());
        }
        let mut primary = self.read_with(&self.rec, &self.chars, img, rect)?;
        let accented = |c: char| ('\u{C0}'..='\u{24F}').contains(&c) && c.is_alphabetic();
        if primary.confidence < ROOMY_SCORE && primary.text.chars().any(accented) {
            check_cancelled(cancel)?;
            let room = bh / 6;
            let roomy = (
                x,
                y.saturating_sub(room),
                bw,
                (bh + room * 2).min(img.h - y.saturating_sub(room)),
            );
            let again = self.read_with(&self.rec, &self.chars, img, roomy)?;
            if again.confidence > primary.confidence {
                primary = again;
            }
        }
        let too_short = primary.text.chars().count() * bh * 2 < bw;
        if (primary.confidence < SURE_SCORE || too_short) && !self.others.is_empty() {
            let first = self.last.load(Ordering::Relaxed);
            let (mut best, mut best_score) =
                (None, if too_short { 0.0 } else { primary.confidence });
            for i in (0..self.others.len()).map(|i| (i + first) % self.others.len()) {
                check_cancelled(cancel)?;
                let (script, model, chars) = &self.others[i];
                let other = self.read_with(model, chars, img, rect)?;
                if other.confidence > best_score && script.wrote(&other.text, other.confidence) {
                    let ordered = if script.right_to_left {
                        logical_order(&other.text)
                    } else {
                        other.text
                    };
                    (best, best_score) = (Some((i, ordered)), other.confidence);
                    if other.confidence >= SURE_SCORE {
                        break;
                    }
                }
            }
            if let Some((i, other)) = best {
                self.last.store(i, Ordering::Relaxed);
                return Ok(RecognizedText {
                    text: other,
                    confidence: best_score,
                    words: Vec::new(),
                });
            }
        }
        Ok(if primary.confidence < TEXT_SCORE {
            RecognizedText::empty()
        } else {
            primary
        })
    }

    fn read_with(
        &self,
        model: &Model,
        chars: &[String],
        img: &BgraPadded<'_>,
        rect: (usize, usize, usize, usize),
    ) -> Result<RecognizedText, String> {
        let (_, _, bw, bh) = rect;
        let width = (bw * REC_HEIGHT).div_ceil(bh).clamp(1, REC_MAX_WIDTH);
        let stride = width.max(REC_MIN_WIDTH);
        let input = NdTensor::from_data(
            [1, 3, REC_HEIGHT, stride],
            img.sample_chw(rect, width, REC_HEIGHT, stride),
        );
        let out = model
            .run_one(input.into(), self.run_options())
            .map_err(|e| e.to_string())?;
        let (shape, probs) = out.into_shape_vec::<f32, 3>().map_err(|e| e.to_string())?;
        if shape[2] != chars.len() {
            return Err(format!(
                "model has {} classes, dictionary {}",
                shape[2],
                chars.len()
            ));
        }
        let decoded = ctc_decode(&probs, shape[2], chars);
        let to_box = stride as f32 / width as f32;
        Ok(RecognizedText {
            text: decoded.text,
            confidence: decoded.confidence,
            words: decoded
                .words
                .into_iter()
                .map(|(a, b, n)| (a * to_box, b * to_box, n))
                .collect(),
        })
    }
}

#[cfg(not(windows))]
impl OcrEngine {
    fn load(
        _base: &BaseOcrPaths,
        threads: usize,
        others: &[(&'static Script, PathBuf, PathBuf)],
    ) -> Result<Self, String> {
        Ok(Self {
            threads,
            pack_ids: others.iter().map(|o| o.0.id).collect(),
        })
    }

    fn matches(&self, threads: usize, others: &[(&'static Script, PathBuf, PathBuf)]) -> bool {
        self.threads == threads
            && self
                .pack_ids
                .iter()
                .copied()
                .eq(others.iter().map(|o| o.0.id))
    }

    fn read(
        &self,
        _bgra: &[u8],
        _w: usize,
        _h: usize,
        cancel: &tokio::sync::watch::Receiver<bool>,
    ) -> Result<Vec<Line>, String> {
        check_cancelled(cancel)?;
        Err("Snapshot OCR is only supported on Windows.".into())
    }
}

/// Lazy-loading OCR runtime with 60-second idle auto-unload and explicit unload support.
pub(crate) struct OcrRuntime {
    cache: IdleCache<OcrEngine>,
}

impl Default for OcrRuntime {
    fn default() -> Self {
        Self {
            cache: IdleCache::new(MODEL_IDLE_TIMEOUT),
        }
    }
}

impl OcrRuntime {
    pub(crate) fn is_loaded(&self) -> bool {
        self.cache.is_loaded()
    }

    /// Immediately drops loaded ONNX models to reclaim memory (e.g. before removing model files
    /// or exiting).
    pub(crate) fn unload(&self) {
        self.cache.unload();
    }

    pub(crate) fn warm_in(&self, root: &Path) {
        let _ = self.load_engine(root, None);
    }

    fn load_engine(
        &self,
        ocr_root: &Path,
        cancel: Option<&tokio::sync::watch::Receiver<bool>>,
    ) -> Result<Arc<OcrEngine>, String> {
        let threads = performance_cores();
        super::models::with_ocr_fs_lock(|| {
            if let Some(cancel) = cancel {
                check_cancelled(cancel)?;
            }
            let base = base_paths_in(ocr_root)
                .ok_or_else(|| "OCRモデルがダウンロードされていません。".to_string())?;
            let installed = installed_pack_paths_in(ocr_root);
            let others: Vec<(&'static Script, PathBuf, PathBuf)> = installed
                .into_iter()
                .filter_map(|(id, onnx, dict)| {
                    SCRIPTS
                        .iter()
                        .find(|script| script.id == id)
                        .map(|script| (script, onnx, dict))
                })
                .collect();
            self.cache.get_or_load(
                |e| e.matches(threads, &others),
                || OcrEngine::load(&base, threads, &others),
            )
        })
    }

    pub(crate) fn read_in(
        &self,
        ocr_root: &Path,
        bgra: &[u8],
        w: usize,
        h: usize,
        cancel: &tokio::sync::watch::Receiver<bool>,
    ) -> Result<Vec<Line>, String> {
        check_cancelled(cancel)?;
        disable_eco_qos();
        let engine = self.load_engine(ocr_root, Some(cancel))?;
        check_cancelled(cancel)?;
        let lines = engine.read(bgra, w, h, cancel)?;
        self.cache.touch(&engine);
        Ok(lines)
    }
}

/// Connected regions of the DB probability map, as `(x, y, w, h)` in map pixels, grown by
/// `UNCLIP_RATIO`.
#[cfg(windows)]
pub(crate) fn text_boxes(prob: &[f32], w: usize, h: usize) -> Vec<(f32, f32, f32, f32)> {
    let mut on: Vec<bool> = prob.iter().map(|&p| p > DET_THRESH).collect();
    // 2x2 dilation matching RapidOCR's `use_dilation` so split strokes join cleanly.
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = y * w + x;
            on[i] = on[i]
                || (x > 0 && on[i - 1])
                || (y > 0 && on[i - w])
                || (x > 0 && y > 0 && on[i - w - 1]);
        }
    }
    let mut seen = vec![false; w * h];
    let mut stack = Vec::new();
    let mut boxes = Vec::new();
    for start in 0..w * h {
        if !on[start] || seen[start] {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        let (mut sum, mut n) = (0f32, 0f32);
        seen[start] = true;
        stack.push(start);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            sum += prob[i];
            n += 1.0;
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < w && ny < h && on[ny * w + nx] && !seen[ny * w + nx] {
                    seen[ny * w + nx] = true;
                    stack.push(ny * w + nx);
                }
            }
        }
        if sum / n < BOX_THRESH {
            continue;
        }
        let (bw, bh) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
        let grow = bw * bh * UNCLIP_RATIO / (2.0 * (bw + bh));
        boxes.push((
            x0 as f32 - grow,
            y0 as f32 - grow,
            bw + grow * 2.0,
            bh + grow * 2.0,
        ));
    }
    boxes
}

/// Reorders visual-order Arabic CTC output back into logical reading order while keeping
/// embedded LTR runs (ASCII letters/digits and punctuation) intact.
#[cfg(any(windows, test))]
pub(crate) fn logical_order(text: &str) -> String {
    let ltr = |c: char| c.is_ascii_alphanumeric() || ":*./%+-".contains(c);
    let mut runs: Vec<&str> = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let len = if ltr(c) {
            rest.find(|c: char| !ltr(c) && c != ' ')
                .unwrap_or(rest.len())
        } else {
            c.len_utf8()
        };
        let run = rest[..len].trim_end_matches(' ');
        runs.push(run);
        runs.extend((run.len()..len).map(|_| " "));
        rest = &rest[len..];
    }
    runs.reverse();
    runs.concat()
}

#[cfg(any(windows, test))]
type Words = Vec<(f32, f32, usize)>;

#[cfg(any(windows, test))]
struct RecognizedText {
    text: String,
    confidence: f32,
    #[cfg_attr(not(windows), allow(dead_code))]
    words: Words,
}

#[cfg(any(windows, test))]
impl RecognizedText {
    fn empty() -> Self {
        Self {
            text: String::new(),
            confidence: 0.0,
            words: Vec::new(),
        }
    }
}

#[cfg(any(windows, test))]
fn ctc_decode(probs: &[f32], classes: usize, chars: &[impl AsRef<str>]) -> RecognizedText {
    let (mut text, mut sum, mut n, mut prev) = (String::new(), 0f32, 0f32, 0);
    let steps = (probs.len() / classes.max(1)).max(1) as f32;
    let (mut words, mut word): (Words, Option<(f32, f32, usize)>) = (Vec::new(), None);
    for (i, step) in probs.chunks_exact(classes).enumerate() {
        let (best, &p) = step
            .iter()
            .enumerate()
            .fold((0, &step[0]), |a, b| if b.1 > a.1 { b } else { a });
        if best != 0 && best != prev {
            let token = chars[best].as_ref();
            text.push_str(token);
            sum += p;
            n += 1.0;
            let at = (i as f32 + 0.5) / steps;
            match (token == " ", &mut word) {
                (true, _) => words.extend(word.take()),
                (false, Some(w)) => (w.1, w.2) = (at, w.2 + 1),
                (false, None) => word = Some((at, at, 1)),
            }
        }
        prev = best;
    }
    words.extend(word);
    if n == 0.0 {
        RecognizedText::empty()
    } else {
        RecognizedText {
            text: text.trim().to_string(),
            confidence: sum / n,
            words,
        }
    }
}

/// Identifies normalized x-cut positions for gaps far wider than normal inter-word spaces.
#[cfg(any(windows, test))]
fn wide_gaps(words: &[(f32, f32, usize)]) -> Vec<f32> {
    let middle = |mut v: Vec<f32>, lower: bool| {
        v.sort_by(f32::total_cmp);
        v.get(v.len().saturating_sub(lower as usize) / 2).copied()
    };
    let Some(pitch) = middle(
        words
            .iter()
            .filter(|w| w.2 > 1)
            .map(|w| (w.1 - w.0) / (w.2 - 1) as f32)
            .collect(),
        false,
    ) else {
        return Vec::new();
    };
    let gaps: Vec<f32> = words.windows(2).map(|w| w[1].0 - w[0].1).collect();
    let usual = middle(
        gaps.iter().copied().filter(|&g| g < pitch * 4.0).collect(),
        true,
    )
    .unwrap_or(pitch * 2.0);
    words
        .windows(2)
        .zip(&gaps)
        .filter(|&(_, &g)| g >= pitch * 4.0 && g >= usual * 1.5)
        .map(|(w, _)| (w[0].1 + w[1].0) / 2.0)
        .collect()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn without_icon(text: String, icon: bool) -> String {
    match text.split_once(' ') {
        Some((first, rest)) if icon && first.chars().count() <= 2 => rest.to_string(),
        _ => text,
    }
}

pub(super) fn is_cjk(c: char) -> bool {
    matches!(
        c,
        '\u{3000}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}' | '\u{FF00}'..='\u{FFEF}'
    )
}

#[cfg(test)]
mod tests;
