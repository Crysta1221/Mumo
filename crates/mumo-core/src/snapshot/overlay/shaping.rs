use std::collections::HashMap;
use std::ops::Range;

use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
    D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_HIT_TEST_METRICS,
    DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteFontCollection, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, GetSysColor, HDC};
use windows::core::{PCWSTR, w};
use windows_numerics::Vector2;

use super::super::ocr::is_cjk;
use super::super::patch::{self, FontFamily, Patch, TextAlign, TextLayout};
use super::selection::Selection;

const OUTLINE_EVERY_PX: f32 = 18.0;
const MAX_FORMAT_CACHE: usize = 64;
const STATUS_PX: f32 = 13.0;
const MIN_TEXT_PX: f32 = 9.0;

#[derive(Clone, Copy)]
struct TextStyle {
    font_size: f32,
    line_spacing: Option<f32>,
    weight: u16,
    font_index: usize,
    italic: bool,
}

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
struct FormatKey {
    font_index: usize,
    weight: u16,
    italic: bool,
    size_tenths: u32,
}

struct FamilyNames {
    names: Vec<Vec<u16>>,
    latin: [Vec<usize>; 3],
    cjk: [Vec<usize>; 3],
}

impl FamilyNames {
    fn resolve(dwrite: &IDWriteFactory) -> Self {
        let mut collection: Option<IDWriteFontCollection> = None;
        let _ = unsafe { dwrite.GetSystemFontCollection(&mut collection, false) };
        let mut names = Vec::new();
        let mut installed = |candidates: &[&str]| -> Vec<usize> {
            let mut found = Vec::new();
            let Some(collection) = collection.as_ref() else {
                return found;
            };
            for &name in candidates {
                let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
                let (mut index, mut exists) = (0u32, windows::core::BOOL(0));
                if unsafe {
                    collection.FindFamilyName(PCWSTR(wide.as_ptr()), &mut index, &mut exists)
                }
                .is_ok()
                    && exists.as_bool()
                {
                    found.push(names.len());
                    names.push(wide);
                }
            }
            found
        };
        let latin = [
            installed(&["Segoe UI", "Arial", "Calibri"]),
            installed(&["Times New Roman", "Georgia", "Cambria"]),
            installed(&["Cascadia Mono", "Consolas", "Courier New"]),
        ];
        let cjk = [
            installed(&["Yu Gothic UI", "Meiryo UI", "Meiryo"]),
            installed(&["Yu Mincho", "MS PMincho", "MS Mincho"]),
            installed(&["BIZ UDGothic", "MS Gothic"]),
        ];
        Self { names, latin, cjk }
    }

    fn candidates(&self, family: FontFamily, cjk: bool) -> &[usize] {
        let index = match family {
            FontFamily::Sans => 0,
            FontFamily::Serif => 1,
            FontFamily::Mono => 2,
        };
        if cjk && !self.cjk[index].is_empty() {
            &self.cjk[index]
        } else {
            &self.latin[index]
        }
    }

    fn get(&self, index: usize) -> PCWSTR {
        self.names
            .get(index)
            .map_or(w!("Segoe UI"), |name| PCWSTR(name.as_ptr()))
    }
}

/// Shared DirectWrite + Direct2D text measurement, hit-testing, and premultiplied
/// BGRA bitmap renderer for the snapshot translation overlay.
pub(super) struct DWriteRenderer {
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    dc_target: Option<ID2D1DCRenderTarget>,
    families: FamilyNames,
    formats: HashMap<FormatKey, IDWriteTextFormat>,
}

impl DWriteRenderer {
    pub fn new() -> Option<Self> {
        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }.ok()?;
        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok()?;
        let families = FamilyNames::resolve(&dwrite_factory);
        Some(Self {
            d2d_factory,
            dwrite_factory,
            dc_target: None,
            families,
            formats: HashMap::new(),
        })
    }

    fn text_format(&mut self, style: TextStyle) -> Option<IDWriteTextFormat> {
        let font_size = style.font_size.max(1.0);
        let key = FormatKey {
            font_index: style.font_index,
            weight: style.weight,
            italic: style.italic,
            size_tenths: (font_size * 10.0).round() as u32,
        };
        if let Some(existing) = self.formats.get(&key) {
            return Some(existing.clone());
        }
        if self.formats.len() >= MAX_FORMAT_CACHE {
            self.formats.clear();
        }
        let dwrite_style = if style.italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        let locale = [0u16];
        let format = unsafe {
            self.dwrite_factory.CreateTextFormat(
                self.families.get(style.font_index),
                None::<&IDWriteFontCollection>,
                DWRITE_FONT_WEIGHT(i32::from(style.weight.clamp(100, 950))),
                dwrite_style,
                DWRITE_FONT_STRETCH_NORMAL,
                key.size_tenths as f32 / 10.0,
                PCWSTR(locale.as_ptr()),
            )
        }
        .ok()?;
        let _ = unsafe { format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP) };
        self.formats.insert(key, format.clone());
        Some(format)
    }

    fn create_layout(
        &mut self,
        style: TextStyle,
        align: TextAlign,
        max_w: f32,
        max_h: f32,
        text: &str,
    ) -> Option<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        let format = self.text_format(style)?;
        let units: Vec<u16> = text.encode_utf16().collect();
        let layout = unsafe {
            self.dwrite_factory
                .CreateTextLayout(&units, &format, max_w.max(1.0), max_h.max(1.0))
        }
        .ok()?;
        let alignment = match align {
            TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        };
        let _ = unsafe { layout.SetTextAlignment(alignment) };
        let _ = unsafe { layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP) };
        if let Some(spacing) = style.line_spacing
            && text.contains('\n')
        {
            unsafe {
                layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, spacing, style.font_size)
            }
            .ok()?;
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics) }.ok()?;
        Some((layout, metrics))
    }

    fn measure_span_width(&mut self, style: TextStyle, text: &str) -> i32 {
        if text.is_empty() {
            return 0;
        }
        let Some((_, metrics)) = self.create_layout(style, TextAlign::Left, 32768.0, 4096.0, text)
        else {
            return 0;
        };
        metrics.widthIncludingTrailingWhitespace.ceil() as i32
    }

    pub fn fit_patch(&mut self, patch: &mut Patch, dpi: i32) {
        let scale = dpi.max(96) as f32 / 96.0;
        let source_cjk = uses_cjk_font(&patch.source);
        let candidates = self.families.candidates(patch.family, source_cjk);
        let fallback = candidates.first().copied().unwrap_or(usize::MAX);
        let estimate = (fallback, patch.em.max(1.0));
        let (mut font_index, mut font_size) = estimate;
        if patch.h == 0 {
            font_size = STATUS_PX * scale;
        } else {
            if let Some(ink) = patch.source_ink.as_ref() {
                (font_index, font_size) = *ink.font_match.get_or_init(|| {
                    self.match_source_font(patch, source_cjk, estimate, ink.width, ink.height)
                });
            }
            if !source_cjk && uses_cjk_font(&patch.text) {
                font_index = self
                    .families
                    .candidates(patch.family, true)
                    .first()
                    .copied()
                    .unwrap_or(font_index);
            }
        }
        patch.font_index = font_index;
        let source_spacing = patch.source_line_spacing.filter(|&spacing| spacing >= font_size);
        for spacing in [source_spacing, None] {
            patch.line_spacing = spacing;
            let style = TextStyle { font_size, ..patch_style(patch) };
            let minimum = if spacing.is_some() { font_size } else { MIN_TEXT_PX * scale };
            patch::fit_patch(patch, font_size, minimum, |font_size, max_w, text| {
                self.measure_text(TextStyle { font_size, ..style }, max_w, text)
            });
            if !patch.rendered.is_empty() || spacing.is_none() {
                break;
            }
        }
    }

    /// Compare the proportions of the recognized line against a few installed faces.
    /// Ink height sets the size. Width rejects poor matches without fitting to the translation.
    fn match_source_font(
        &mut self,
        patch: &Patch,
        cjk: bool,
        fallback: (usize, f32),
        source_width: i32,
        source_height: i32,
    ) -> (usize, f32) {
        let mut candidates = [usize::MAX; 3];
        let installed = self.families.candidates(patch.family, cjk);
        candidates[..installed.len()].copy_from_slice(installed);
        let mut best = fallback;
        let mut best_error = 0.15;
        for font_index in candidates.into_iter().take(installed.len()) {
            let style = TextStyle {
                font_index,
                font_size: fallback.1,
                ..patch_style(patch)
            };
            let Some((layout, metrics)) =
                self.create_layout(style, TextAlign::Left, 32768.0, 1024.0, &patch.source)
            else {
                continue;
            };
            let Ok(ink) = (unsafe { layout.GetOverhangMetrics() }) else {
                continue;
            };
            let width = metrics.layoutWidth + ink.left + ink.right;
            let height = metrics.layoutHeight + ink.top + ink.bottom;
            let ratio = source_height as f32 / height;
            if width <= 0.0 || !(0.80..=1.20).contains(&ratio) {
                continue;
            }
            let error = (width * ratio / source_width.max(1) as f32 - 1.0).abs();
            if error < best_error {
                best = (font_index, style.font_size * ratio);
                // Prefer the earlier system face when the difference is within pixel noise.
                best_error = error - 0.02;
            }
        }
        best
    }

    fn measure_text(&mut self, style: TextStyle, max_w: i32, text: &str) -> Option<TextLayout> {
        let (layout, metrics) = self.create_layout(style, TextAlign::Left, 32768.0, 32768.0, text)?;
        let (wrapped, layout, metrics) =
            if metrics.width.ceil() as i32 <= max_w && !text.contains('\r') {
                (text.to_owned(), layout, metrics)
            } else {
                let wrapped =
                    patch::wrap_lines_with(text, max_w, |s| self.measure_span_width(style, s));
                let (layout, metrics) =
                    self.create_layout(style, TextAlign::Left, 32768.0, 32768.0, &wrapped)?;
                (wrapped, layout, metrics)
            };
        let (top, bottom) = vertical_ink(&layout, &metrics);
        Some(TextLayout {
            text: wrapped,
            width: metrics.width.ceil() as i32,
            ink_height: (bottom - top).ceil() as i32,
        })
    }

    #[cfg(test)]
    pub fn measure_prefix_width(&mut self, patch: &Patch, prefix: &str) -> i32 {
        self.measure_span_width(patch_style(patch), prefix)
    }

    pub fn hit_test(&mut self, patch: &Patch, local_x: f32, local_y: f32) -> Option<usize> {
        if patch.rendered.is_empty() {
            return Some(0);
        }
        let (left, _) = patch.source_inset();
        let (layout, metrics) = self.create_layout(
            patch_style(patch),
            patch.align,
            (patch.w - left).max(1) as f32,
            patch.h.max(1) as f32,
            &patch.rendered,
        )?;
        let origin_y = text_origin_y(&layout, &metrics, patch);
        let (mut is_trailing, mut is_inside) =
            (windows::core::BOOL(0), windows::core::BOOL(0));
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            layout.HitTestPoint(
                local_x - left as f32,
                local_y - origin_y,
                &mut is_trailing,
                &mut is_inside,
                &mut hit,
            )
        }
        .ok()?;
        let pos = hit.textPosition as usize;
        let step = if is_trailing.as_bool() {
            hit.length as usize
        } else {
            0
        };
        Some(pos.saturating_add(step))
    }

    fn ensure_dc_target(&mut self) -> Option<ID2D1DCRenderTarget> {
        if let Some(target) = &self.dc_target {
            return Some(target.clone());
        }
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let target = unsafe { self.d2d_factory.CreateDCRenderTarget(&props) }.ok()?;
        self.dc_target = Some(target.clone());
        Some(target)
    }

    pub fn render_to_dc(
        &mut self,
        hdc: HDC,
        width: i32,
        height: i32,
        patches: &[Patch],
        selection: Option<Selection>,
    ) -> bool {
        for _attempt in 0..2 {
            let Some(target) = self.ensure_dc_target() else {
                return false;
            };
            let bounds = RECT {
                left: 0,
                top: 0,
                right: width.max(1),
                bottom: height.max(1),
            };
            if unsafe { target.BindDC(hdc, &bounds) }.is_err() {
                self.dc_target = None;
                continue;
            }
            unsafe {
                target.BeginDraw();
                target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                let clear = D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                };
                target.Clear(Some(&clear));
            }
            self.draw_scene(&target, patches, selection);
            match unsafe { target.EndDraw(None, None) } {
                Ok(()) => return true,
                Err(err) if err.code() == D2DERR_RECREATE_TARGET => {
                    self.dc_target = None;
                }
                Err(_) => return false,
            }
        }
        false
    }

    fn draw_scene(
        &mut self,
        target: &ID2D1DCRenderTarget,
        patches: &[Patch],
        selection: Option<Selection>,
    ) {
        let hi_bg_color = bgr_to_d2d(unsafe { GetSysColor(COLOR_HIGHLIGHT) }, 1.0);
        let hi_fg_color = bgr_to_d2d(unsafe { GetSysColor(COLOR_HIGHLIGHTTEXT) }, 1.0);
        let hi_bg_brush = unsafe { target.CreateSolidColorBrush(&hi_bg_color, None) }.ok();
        let hi_fg_brush = unsafe { target.CreateSolidColorBrush(&hi_fg_color, None) }.ok();

        // Pass 1: paint solid fills, repaired picture backdrops, or translucent soft pills.
        let mut pill_backdrops = Vec::new();
        for (index, p) in patches
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.rendered.is_empty())
        {
            let rect = D2D_RECT_F {
                left: p.x as f32,
                top: p.y as f32,
                right: (p.x + p.w) as f32,
                bottom: (p.y + p.h) as f32,
            };
            if let Some(b) = &p.backdrop {
                let mut painted_bitmap = false;
                if !b.bgra.is_empty() && (b.w, b.h) == (p.w, p.h) {
                    let bmp_props = D2D1_BITMAP_PROPERTIES {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.0,
                        dpiY: 96.0,
                    };
                    if let Ok(bitmap) = unsafe {
                        target.CreateBitmap(
                            D2D_SIZE_U {
                                width: b.w as u32,
                                height: b.h as u32,
                            },
                            Some(b.bgra.as_ptr().cast()),
                            b.w as u32 * 4,
                            &bmp_props,
                        )
                    } {
                        unsafe {
                            target.DrawBitmap(
                                &bitmap,
                                Some(&rect),
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                                None,
                            );
                        }
                        painted_bitmap = true;
                    }
                }
                if !painted_bitmap {
                    // Fallback for complex textured/video backgrounds: rounded translucent pill
                    // so the translation remains readable instead of disappearing.
                    let radius = (p.h as f32 * 0.22).clamp(3.0, 6.0);
                    let rounded = D2D1_ROUNDED_RECT {
                        rect,
                        radiusX: radius,
                        radiusY: radius,
                    };
                    let pill_bg = bgr_to_d2d(p.bg, 0.88);
                    if let Ok(brush) = unsafe { target.CreateSolidColorBrush(&pill_bg, None) } {
                        unsafe { target.FillRoundedRectangle(&rounded, &brush) };
                    }
                    let pill_border = bgr_to_d2d(p.fg, 0.16);
                    if let Ok(border_brush) =
                        unsafe { target.CreateSolidColorBrush(&pill_border, None) }
                    {
                        unsafe { target.DrawRoundedRectangle(&rounded, &border_brush, 1.0, None) };
                    }
                    pill_backdrops.push(index);
                }
                continue;
            }
            let bg = bgr_to_d2d(p.bg, 1.0);
            // Only erase the source ink box. Space borrowed by a longer translation
            // already has its original background, including adjacent UI details.
            let source = p.source_bounds.map_or(rect, |[left, top, right, bottom]| {
                D2D_RECT_F {
                    left: (left as f32).max(rect.left),
                    top: (top as f32).max(rect.top),
                    right: (right as f32).min(rect.right),
                    bottom: (bottom as f32).min(rect.bottom),
                }
            });
            if source.left < source.right
                && source.top < source.bottom
                && let Ok(brush) = unsafe { target.CreateSolidColorBrush(&bg, None) }
            {
                unsafe { target.FillRectangle(&source, &brush) };
            }
        }

        // Pass 2: draw clipped DirectWrite text (plus optional backdrop halo & selection).
        for (index, p) in patches
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.rendered.is_empty())
        {
            let clip_rect = D2D_RECT_F {
                left: p.x as f32,
                top: p.y as f32,
                right: (p.x + p.w) as f32,
                bottom: (p.y + p.h) as f32,
            };
            let (left, _) = p.source_inset();
            let Some((layout, metrics)) = self.create_layout(
                patch_style(p),
                p.align,
                (p.w - left).max(1) as f32,
                p.h.max(1) as f32,
                &p.rendered,
            ) else {
                continue;
            };
            for &(start, length) in &p.bold_ranges {
                if length > 0 {
                    let _ = unsafe {
                        layout.SetFontWeight(
                            DWRITE_FONT_WEIGHT(700),
                            DWRITE_TEXT_RANGE {
                                startPosition: start,
                                length,
                            },
                        )
                    };
                }
            }
            let origin_y = p.y as f32 + text_origin_y(&layout, &metrics, p);
            let origin = Vector2 {
                X: (p.x + left) as f32,
                Y: origin_y,
            };
            unsafe { target.PushAxisAlignedClip(&clip_rect, D2D1_ANTIALIAS_MODE_ALIASED) };

            if p.backdrop.is_some() && !pill_backdrops.contains(&index) {
                let reach = (p.font_size / OUTLINE_EVERY_PX).round().max(1.0);
                let outline = bgr_to_d2d(outline_color(p.fg), 0.78);
                if let Ok(outline_brush) = unsafe { target.CreateSolidColorBrush(&outline, None) } {
                    for (dx, dy) in [
                        (-1.0, -1.0),
                        (0.0, -1.0),
                        (1.0, -1.0),
                        (-1.0, 0.0),
                        (1.0, 0.0),
                        (-1.0, 1.0),
                        (0.0, 1.0),
                        (1.0, 1.0),
                    ] {
                        let offset_origin = Vector2 {
                            X: origin.X + dx * reach,
                            Y: origin.Y + dy * reach,
                        };
                        unsafe {
                            target.DrawTextLayout(
                                offset_origin,
                                &layout,
                                &outline_brush,
                                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                            );
                        }
                    }
                }
            }

            let fg = bgr_to_d2d(p.fg, 1.0);
            if let Ok(fg_brush) = unsafe { target.CreateSolidColorBrush(&fg, None) } {
                unsafe {
                    target.DrawTextLayout(
                        origin,
                        &layout,
                        &fg_brush,
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                }
            }

            let selected = selection.map_or(0..0, |s| s.span(index, p.rendered.len()));
            if !selected.is_empty()
                && let (Some(bg_b), Some(fg_b)) = (hi_bg_brush.as_ref(), hi_fg_brush.as_ref())
            {
                draw_selection_rects(
                    target,
                    &layout,
                    origin,
                    &p.rendered,
                    selected,
                    bg_b,
                    fg_b,
                );
            }

            unsafe { target.PopAxisAlignedClip() };
        }
    }
}

fn vertical_ink(layout: &IDWriteTextLayout, metrics: &DWRITE_TEXT_METRICS) -> (f32, f32) {
    if let Ok(overhang) = unsafe { layout.GetOverhangMetrics() } {
        let (top, bottom) = (-overhang.top, metrics.layoutHeight + overhang.bottom);
        if bottom > top {
            return (top, bottom);
        }
    }
    (0.0, metrics.height)
}

fn text_origin_y(layout: &IDWriteTextLayout, metrics: &DWRITE_TEXT_METRICS, patch: &Patch) -> f32 {
    // Keep the first visible text at the source position as line count changes.
    let (top, bottom) = vertical_ink(layout, metrics);
    let height = patch.h as f32;
    let origin = if patch.source_bounds.is_some() {
        patch.source_inset().1 as f32 - top
    } else {
        (height - metrics.height) * 0.5
    };
    origin.clamp(-top, (height - bottom).max(-top))
}

fn uses_cjk_font(text: &str) -> bool {
    let mut cjk = 0;
    let mut letters = 0;
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        letters += 1;
        cjk += usize::from(is_cjk(c));
    }
    cjk > 0 && cjk >= letters - cjk
}

fn patch_style(patch: &Patch) -> TextStyle {
    TextStyle {
        font_size: patch.font_size,
        line_spacing: patch.line_spacing,
        weight: patch.weight,
        font_index: patch.font_index,
        italic: patch.italic,
    }
}

fn bgr_to_d2d(bgr: u32, alpha: f32) -> D2D1_COLOR_F {
    let r = (bgr & 0xFF) as f32 / 255.0;
    let g = ((bgr >> 8) & 0xFF) as f32 / 255.0;
    let b = ((bgr >> 16) & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F { r, g, b, a: alpha }
}

fn outline_color(fg: u32) -> u32 {
    let (r, g, b) = (fg & 0xFF, (fg >> 8) & 0xFF, (fg >> 16) & 0xFF);
    if r * 3 + g * 6 + b > 1275 {
        0x0000_0000
    } else {
        0x00FF_FFFF
    }
}

fn draw_selection_rects(
    target: &ID2D1DCRenderTarget,
    layout: &IDWriteTextLayout,
    origin: Vector2,
    text: &str,
    selected: Range<usize>,
    bg_brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    fg_brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
) {
    let start_u16 = text[..selected.start].encode_utf16().count() as u32;
    let len_u16 = text[selected.start..selected.end].encode_utf16().count() as u32;
    if len_u16 == 0 {
        return;
    }
    let mut count = 0u32;
    let _ = unsafe {
        layout.HitTestTextRange(start_u16, len_u16, origin.X, origin.Y, None, &mut count)
    };
    if count == 0 {
        return;
    }
    let mut hit_metrics = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
    let mut actual = 0u32;
    if unsafe {
        layout.HitTestTextRange(
            start_u16,
            len_u16,
            origin.X,
            origin.Y,
            Some(&mut hit_metrics),
            &mut actual,
        )
    }
    .is_err()
    {
        return;
    }
    for m in hit_metrics.iter().take(actual as usize) {
        let hit_rect = D2D_RECT_F {
            left: m.left,
            top: m.top,
            right: m.left + m.width,
            bottom: m.top + m.height,
        };
        unsafe {
            target.FillRectangle(&hit_rect, bg_brush);
            target.PushAxisAlignedClip(&hit_rect, D2D1_ANTIALIAS_MODE_ALIASED);
            target.DrawTextLayout(
                origin,
                layout,
                fg_brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
            target.PopAxisAlignedClip();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::snapshot::patch::SourceInk;

    #[test]
    fn fits_visible_glyphs_even_when_the_line_box_is_taller_than_the_capture() {
        let mut renderer = DWriteRenderer::new().expect("DirectWrite renderer");
        let mut patch = Patch::status("SAVE", 160);
        patch.em = 28.0;
        patch.h = 24;
        patch.max_h = 24;
        renderer.fit_patch(&mut patch, 96);
        assert_eq!(patch.rendered, patch.text);
        assert_eq!(patch.font_size, 28.0);
        assert_eq!(patch.h, 24);
    }

    #[test]
    fn matches_source_ink_size_and_reuses_it_for_retranslation() {
        let mut renderer = DWriteRenderer::new().expect("DirectWrite renderer");
        let font_index = renderer.families.candidates(FontFamily::Sans, false)[0];
        let source = "Display settings";
        let (layout, metrics) = renderer
            .create_layout(
                TextStyle {
                    font_size: 20.0,
                    line_spacing: None,
                    font_index,
                    weight: 400,
                    italic: false,
                },
                TextAlign::Left,
                300.0,
                40.0,
                source,
            )
            .expect("reference layout");
        let ink = unsafe { layout.GetOverhangMetrics() }.expect("reference ink");
        let source_ink = Arc::new(SourceInk {
            width: (metrics.layoutWidth + ink.left + ink.right).round() as i32,
            height: (metrics.layoutHeight + ink.top + ink.bottom).round() as i32,
            font_match: Default::default(),
        });
        let mut patch = Patch::status("Screen settings", 300);
        patch.h = 38;
        patch.em = 18.0;
        patch.source = source.into();
        patch.source_ink = Some(source_ink.clone());
        let mut retranslated = patch.clone();

        renderer.fit_patch(&mut patch, 96);
        assert_eq!(patch.font_index, font_index);
        assert!((patch.font_size - 20.0).abs() < 1.0);
        assert_eq!(
            source_ink.font_match.get(),
            Some(&(font_index, patch.font_size))
        );

        retranslated.text = "Display preferences".into();
        renderer.fit_patch(&mut retranslated, 96);
        assert_eq!(retranslated.font_size, patch.font_size);
        assert_eq!(retranslated.font_index, patch.font_index);
    }

    #[test]
    fn parses_inline_bold_tags_into_clean_rendered_text_and_bold_ranges() {
        let mut renderer = DWriteRenderer::new().expect("DirectWrite renderer");
        let mut patch = Patch::status("Click <b>Save</b> now", 240);
        patch.em = 16.0;
        patch.h = 28;
        patch.max_h = 28;
        renderer.fit_patch(&mut patch, 96);
        assert_eq!(patch.rendered, "Click Save now");
        assert_eq!(patch.bold_ranges, vec![(6, 4)]);
    }

    #[test]
    fn truncates_tight_single_line_label_with_ellipsis_instead_of_dropping() {
        let mut renderer = DWriteRenderer::new().expect("DirectWrite renderer");
        let mut patch = Patch::status("非常に長い設定ボタンのラベル文字列", 48);
        patch.one_line = true;
        patch.em = 14.0;
        patch.h = 20;
        patch.max_w = 48;
        patch.max_h = 20;
        renderer.fit_patch(&mut patch, 96);
        assert!(!patch.rendered.is_empty());
        assert!(patch.rendered.ends_with('…'));
    }
}
