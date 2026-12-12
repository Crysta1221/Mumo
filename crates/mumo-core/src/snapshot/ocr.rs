//! PP-OCRv6 small CPU inference (DB detection + CTC recognition) and optional
//! PP-OCRv5 language pack fallback, plus paragraph grouping and reading order.
//!
//! All models are loaded on demand from `%APPDATA%\Mumo\ocr\` using `rten::Model::load_file`
//! and automatically unloaded after 60 seconds of inactivity to reclaim ~80 MB of RAM.

use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

#[cfg(windows)]
use rayon::prelude::*;
#[cfg(windows)]
use rten::{Model, RunOptions, ThreadPool};
#[cfg(windows)]
use rten_tensor::NdTensor;

use super::models::{BaseOcrPaths, base_paths_in, installed_pack_paths_in};
#[cfg(windows)]
use super::patch;
use super::patch::{FontFamily, Glyphs, TextAlign};

const IDLE_UNLOAD_TIMEOUT: Duration = Duration::from_secs(60);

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
const ROW_GAP: i32 = 8;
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
        let (text, score, words) =
            self.recognize(img, (x, top, bw, bottom.saturating_sub(top)), cancel)?;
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
    ) -> Result<(String, f32, Words), String> {
        check_cancelled(cancel)?;
        let (x, y, bw, bh) = rect;
        if bw == 0 || bh == 0 {
            return Ok((String::new(), 0.0, Vec::new()));
        }
        let (mut text, mut score, mut words) = self.read_with(&self.rec, &self.chars, img, rect)?;
        let accented = |c: char| ('\u{C0}'..='\u{24F}').contains(&c) && c.is_alphabetic();
        if score < ROOMY_SCORE && text.chars().any(accented) {
            check_cancelled(cancel)?;
            let room = bh / 6;
            let roomy = (
                x,
                y.saturating_sub(room),
                bw,
                (bh + room * 2).min(img.h - y.saturating_sub(room)),
            );
            let (again, again_score, again_words) =
                self.read_with(&self.rec, &self.chars, img, roomy)?;
            if again_score > score {
                (text, score, words) = (again, again_score, again_words);
            }
        }
        let too_short = text.chars().count() * bh * 2 < bw;
        if (score < SURE_SCORE || too_short) && !self.others.is_empty() {
            let first = self.last.load(Ordering::Relaxed);
            let (mut best, mut best_score) = (None, if too_short { 0.0 } else { score });
            for i in (0..self.others.len()).map(|i| (i + first) % self.others.len()) {
                check_cancelled(cancel)?;
                let (script, model, chars) = &self.others[i];
                let (other, other_score, _) = self.read_with(model, chars, img, rect)?;
                if other_score > best_score && script.wrote(&other, other_score) {
                    let ordered = if script.right_to_left {
                        logical_order(&other)
                    } else {
                        other
                    };
                    (best, best_score) = (Some((i, ordered)), other_score);
                    if other_score >= SURE_SCORE {
                        break;
                    }
                }
            }
            if let Some((i, other)) = best {
                self.last.store(i, Ordering::Relaxed);
                return Ok((other, best_score, Vec::new()));
            }
        }
        Ok(if score < TEXT_SCORE {
            (String::new(), 0.0, Vec::new())
        } else {
            (text, score, words)
        })
    }

    fn read_with(
        &self,
        model: &Model,
        chars: &[String],
        img: &BgraPadded<'_>,
        rect: (usize, usize, usize, usize),
    ) -> Result<(String, f32, Words), String> {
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
        let (text, score, words) = ctc_decode(&probs, shape[2], chars);
        let to_box = stride as f32 / width as f32;
        Ok((
            text,
            score,
            words
                .into_iter()
                .map(|(a, b, n)| (a * to_box, b * to_box, n))
                .collect(),
        ))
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

struct IdleSlot<T> {
    value: Option<Arc<T>>,
    last_used: Instant,
    watcher_running: bool,
}

struct IdleCache<T: Send + Sync + 'static> {
    slot: Arc<Mutex<IdleSlot<T>>>,
    idle_timeout: Duration,
}

impl<T: Send + Sync + 'static> IdleCache<T> {
    fn new(idle_timeout: Duration) -> Self {
        Self {
            slot: Arc::new(Mutex::new(IdleSlot {
                value: None,
                last_used: Instant::now(),
                watcher_running: false,
            })),
            idle_timeout,
        }
    }

    #[cfg(test)]
    fn is_loaded(&self) -> bool {
        self.slot.lock().expect("ocr runtime lock").value.is_some()
    }

    fn unload(&self) {
        self.slot.lock().expect("ocr runtime lock").value = None;
    }

    fn get_or_load(
        &self,
        matches: impl Fn(&T) -> bool,
        load: impl FnOnce() -> Result<T, String>,
    ) -> Result<Arc<T>, String> {
        let mut guard = self.slot.lock().expect("ocr runtime lock");
        if let Some(existing) = guard.value.as_ref().filter(|v| matches(v)).cloned() {
            guard.last_used = Instant::now();
            self.ensure_watcher(&mut guard);
            return Ok(existing);
        }
        let loaded = Arc::new(load()?);
        guard.value = Some(loaded.clone());
        guard.last_used = Instant::now();
        self.ensure_watcher(&mut guard);
        Ok(loaded)
    }

    fn touch(&self) {
        let mut guard = self.slot.lock().expect("ocr runtime lock");
        if guard.value.is_some() {
            guard.last_used = Instant::now();
            self.ensure_watcher(&mut guard);
        }
    }

    fn ensure_watcher(&self, guard: &mut IdleSlot<T>) {
        if guard.watcher_running {
            return;
        }
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        guard.watcher_running = true;
        let slot = self.slot.clone();
        let idle_timeout = self.idle_timeout;
        handle.spawn(async move {
            loop {
                let wait = {
                    let mut guard = slot.lock().expect("ocr runtime lock");
                    if guard.value.is_none() {
                        guard.watcher_running = false;
                        return;
                    }
                    let elapsed = guard.last_used.elapsed();
                    if elapsed >= idle_timeout {
                        guard.value = None;
                        guard.watcher_running = false;
                        return;
                    }
                    idle_timeout - elapsed
                };
                tokio::time::sleep(wait).await;
            }
        });
    }
}

/// Lazy-loading OCR runtime with 60-second idle auto-unload and explicit unload support.
pub(crate) struct OcrRuntime {
    cache: IdleCache<OcrEngine>,
}

impl Default for OcrRuntime {
    fn default() -> Self {
        Self::with_idle_timeout(IDLE_UNLOAD_TIMEOUT)
    }
}

impl OcrRuntime {
    pub(crate) fn with_idle_timeout(idle_timeout: Duration) -> Self {
        Self {
            cache: IdleCache::new(idle_timeout),
        }
    }

    #[allow(dead_code)]
    pub(crate) fn is_loaded(&self) -> bool {
        #[cfg(test)]
        {
            self.cache.is_loaded()
        }
        #[cfg(not(test))]
        {
            self.cache
                .slot
                .lock()
                .expect("ocr runtime lock")
                .value
                .is_some()
        }
    }

    /// Immediately drops loaded ONNX models to reclaim memory (e.g. before removing model files
    /// or exiting).
    pub(crate) fn unload(&self) {
        self.cache.unload();
    }

    pub(crate) fn warm_in(&self, root: &Path) {
        if self.load_engine(root, None).is_ok() {
            self.cache.touch();
        }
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
        self.cache.touch();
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
fn ctc_decode(probs: &[f32], classes: usize, chars: &[impl AsRef<str>]) -> (String, f32, Words) {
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
        (String::new(), 0.0, Vec::new())
    } else {
        (text.trim().to_string(), sum / n, words)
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

#[cfg_attr(not(windows), allow(dead_code))]
fn reading_order(lines: &mut [Line]) {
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
    let mut group: Vec<usize> = (0..blocks.len()).collect();
    for i in 0..blocks.len() {
        for j in i + 1..blocks.len() {
            if group[i] != group[j] && alike(&blocks[i], &blocks[j]) {
                let (keep, gone) = (group[i], group[j]);
                group
                    .iter_mut()
                    .filter(|g| **g == gone)
                    .for_each(|g| *g = keep);
            }
        }
    }
    (0..blocks.len())
        .map(|name| (0..blocks.len()).filter(|&i| group[i] == name).collect())
        .filter(|m: &Vec<usize>| !m.is_empty())
        .collect()
}

pub(super) fn is_cjk(c: char) -> bool {
    matches!(
        c,
        '\u{3000}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}' | '\u{FF00}'..='\u{FFEF}'
    )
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
mod tests {
    use super::super::models::OPTIONAL_PACKS;
    use super::*;

    fn at(x: i32, y: i32, w: i32, h: i32, text: &str) -> Line {
        Line {
            glyphs: Glyphs {
                x,
                y,
                w,
                h,
                letters: h,
                bg: [0; 3],
                fg: [255; 3],
                stem: 2,
                family: FontFamily::Sans,
                italic: false,
                icon: false,
                picture: false,
            },
            text: text.into(),
        }
    }

    fn l(x: i32, y: i32, w: i32, text: &str) -> Line {
        at(x, y, w, 18, text)
    }

    #[test]
    fn scripts_match_models_catalog_ids() {
        let script_ids: Vec<_> = SCRIPTS.iter().map(|s| s.id).collect();
        let pack_ids: Vec<_> = OPTIONAL_PACKS.iter().map(|p| p.id).collect();
        assert_eq!(script_ids, pack_ids);
    }

    #[test]
    fn paragraphs_group_wrapped_prose_columns_and_japanese_without_spaces() {
        let wrapped = [
            l(0, 0, 500, "The quick update changes how"),
            l(0, 24, 300, "tasks are scheduled."),
        ];
        let joined = paragraphs(&wrapped);
        assert_eq!(joined.len(), 1);
        assert_eq!(
            joined[0].text,
            "The quick update changes how tasks are scheduled."
        );

        let columns = [
            l(0, 0, 200, "Create standalone project"),
            l(300, 0, 200, "Project Online PWA data is"),
            l(0, 24, 210, "files, or connect to share"),
            l(300, 24, 190, "saved to the SharePoint"),
            l(0, 48, 120, "your projects."),
            l(300, 48, 140, "content database."),
        ];
        let col_texts: Vec<_> = paragraphs(&columns).into_iter().map(|b| b.text).collect();
        assert_eq!(
            col_texts,
            [
                "Create standalone project files, or connect to share your projects.",
                "Project Online PWA data is saved to the SharePoint content database.",
            ]
        );

        let ja = [
            l(0, 0, 400, "取扱説明書をよく読んで、"),
            l(0, 26, 400, "正しく使ってください。"),
        ];
        assert_eq!(
            paragraphs(&ja)[0].text,
            "取扱説明書をよく読んで、正しく使ってください。"
        );
    }

    #[test]
    fn match_rows_and_columns_unify_label_sizes() {
        let block = |x, (y, h), em, bold, fg| {
            let glyphs = Glyphs {
                x,
                y,
                w: 40,
                h,
                letters: h,
                bg: [40, 120, 40],
                fg,
                stem: 1,
                family: FontFamily::Sans,
                italic: false,
                icon: false,
                picture: false,
            };
            Block {
                glyphs,
                lines: 1,
                line_spacing: None,
                em: em as f32,
                weight: if bold { 700 } else { 400 },
                family: FontFamily::Sans,
                italic: false,
                align: TextAlign::Left,
                text: "x".into(),
            }
        };
        let (white, black, label, heading) = ([255; 3], [0; 3], (0, 14), (-6, 22));
        let mut row = [
            block(0, label, 17, true, white),
            block(50, label, 13, false, white),
            block(100, label, 17, true, white),
            block(150, label, 12, false, black),
            block(200, heading, 19, true, white),
        ];
        match_rows(&mut row);
        let got: Vec<_> = row
            .iter()
            .map(|b| (b.em.round() as i32, b.weight >= 700))
            .collect();
        assert_eq!(
            got,
            [(17, true), (17, true), (17, true), (12, false), (19, true)]
        );
    }

    #[test]
    fn font_size_separates_cjk_latin_and_detects_centered_paragraphs() {
        let jp = font_size(18, "設定を保存");
        let accented = font_size(18, "Résumé");
        let lower = font_size(12, "save");
        assert!((jp - (17.0 / 0.88)).abs() < 0.05);
        assert!((accented - (17.0 / 0.72)).abs() < 0.05);
        assert!((lower - (11.0 / 0.52)).abs() < 0.05);

        let centered = [
            l(90, 0, 120, "Centered first line for paragraph detection"),
            l(110, 22, 80, "second line here"),
        ];
        let blocks = paragraphs(&centered);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].align, TextAlign::Center);
    }

    #[test]
    fn a_trimmed_line_does_not_make_a_paragraph_right_aligned() {
        let mut continuation = l(72, 37, 668, "や記号付きのラベルも翻訳されます。");
        continuation.glyphs.icon = true;
        let blocks = paragraphs(&[
            l(10, 0, 730, "翻訳できない場合は、続きがここに表示されます。また、"),
            continuation,
        ]);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].align, TextAlign::Left);
        assert_eq!(blocks[0].line_spacing, Some(37.0));
    }

    #[test]
    fn ctc_decode_and_wide_gaps_and_arabic_rtl() {
        let chars = ["", "a", "b"];
        #[rustfmt::skip]
        let probs = [
            0.1, 0.8, 0.1,
            0.1, 0.8, 0.1,
            0.9, 0.0, 0.1,
            0.1, 0.8, 0.1,
            0.0, 0.1, 0.9,
        ];
        assert_eq!(ctc_decode(&probs, 3, &chars).0, "aab");
        assert!(ctc_decode(&[0.3, 0.4, 0.3], 3, &["", "a", "b"]).1 < TEXT_SCORE);

        let word =
            |start: f32, letters: usize| (start, start + 0.02 * (letters - 1) as f32, letters);
        let menu = [word(0.0, 6), word(0.15, 4), word(0.36, 4), word(0.58, 5)];
        assert_eq!(wide_gaps(&menu).len(), 2);

        assert_eq!(logical_order("2026 ابحرم"), "مرحبا 2026");
        assert_eq!(logical_order("ابت hello world مالس"), "سلام hello world تبا");
    }

    #[test]
    fn script_wrote_filters_foreign_guesses() {
        let cyrillic = SCRIPTS.iter().find(|s| s.id == "cyrillic").unwrap();
        let korean = SCRIPTS.iter().find(|s| s.id == "korean").unwrap();
        assert!(cyrillic.wrote("Язык можно изменить", 0.6));
        assert!(!cyrillic.wrote("Mnopeite va alξEtE tn", 0.95));
        assert!(korean.wrote("Windows 설정", 0.95));
        assert!(!korean.wrote("Windows 설정", 0.6));
    }

    #[tokio::test]
    async fn runtime_auto_unloads_after_idle_timeout_and_on_explicit_unload() {
        let cache = IdleCache::new(Duration::from_millis(40));
        let loaded = cache
            .get_or_load(|_| false, || Ok("loaded-engine".to_string()))
            .unwrap();
        assert_eq!(loaded.as_str(), "loaded-engine");
        assert!(cache.is_loaded());

        tokio::time::sleep(Duration::from_millis(120)).await;
        assert!(!cache.is_loaded());

        let _ = cache
            .get_or_load(|_| false, || Ok("reloaded".to_string()))
            .unwrap();
        assert!(cache.is_loaded());
        cache.unload();
        assert!(!cache.is_loaded());
    }

    #[test]
    fn sample_chw_uses_area_averaging_to_preserve_thin_strokes_on_downscale() {
        // 9x3 white canvas with a 1px black vertical stroke at x=3, downscaled 3x to 3x1.
        let (w, h) = (9usize, 3usize);
        let mut bgra = vec![255u8; w * h * 4];
        for y in 0..h {
            let idx = (y * w + 3) * 4;
            bgra[idx..idx + 3].copy_from_slice(&[0, 0, 0]);
        }
        let img = BgraPadded::from_bgra_padded(&bgra, w, h, 0);
        let sampled = img.sample_chw((0, 0, w, h), 3, 1, 3);
        // Output column 1 covers source columns [3..6), where 1 of 3 columns is -1.0 and 2 are +1.0.
        let expected = (1.0 + 1.0 - 1.0) / 3.0;
        assert!(
            (sampled[1] - expected).abs() < 1e-4,
            "expected area-averaged stroke {expected}, got {}",
            sampled[1]
        );
        // Untouched columns 0 and 2 remain pure white (+1.0).
        assert!((sampled[0] - 1.0).abs() < 1e-4);
        assert!((sampled[2] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn read_in_aborts_immediately_when_cancelled() {
        let runtime = OcrRuntime::default();
        let empty_dir = tempfile::tempdir().unwrap();
        let (_tx, rx) = tokio::sync::watch::channel(true);
        let err = runtime
            .read_in(empty_dir.path(), &[0u8; 16], 2, 2, &rx)
            .expect_err("cancelled OCR must abort before model check");
        assert_eq!(err, OCR_CANCELLED);
    }
}
