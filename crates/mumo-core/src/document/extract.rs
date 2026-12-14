use anyhow::{Result, ensure};
use hayro::hayro_interpret::{
    self as hi, Device, DrawMode, DrawProps, Paint, RectExt, RenderContent, TransformExt,
    font::{Glyph as PdfGlyph, GlyphRun},
    hayro_cmap::BfString,
};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, BezPath, Point, Rect, Shape};

use super::types::{DocumentRect, DocumentTypography};

#[derive(Clone)]
pub(super) struct Glyph {
    pub code: u32,
    pub advance: f32,
    pub center: (f32, f32),
}

pub(super) struct Run {
    pub id: usize,
    pub text: String,
    pub bounds: DocumentRect,
    pub size: f32,
    pub baseline: f32,
    pub color: [u8; 4],
    pub style: DocumentTypography,
    pub math: bool,
    pub glyphs: Vec<Glyph>,
}

pub(super) struct PageIr {
    pub width: f32,
    pub height: f32,
    pub page_to_layout: Affine,
    pub layout_to_display: Affine,
    pub runs: Vec<Run>,
    pub obstacles: Vec<DocumentRect>,
    pub unsupported: bool,
}

fn rect(r: Rect) -> DocumentRect {
    DocumentRect {
        x: r.x0 as f32,
        y: r.y0 as f32,
        width: r.width() as f32,
        height: r.height() as f32,
    }
}

pub(super) fn read(page: &Page<'_>) -> Result<PageIr> {
    // Hayro's initial transform accounts for the crop box and rotation. UserUnit
    // is a physical scale applied on top of PDF default user space.
    let unit = page.raw().get::<f32>(b"UserUnit").unwrap_or(1.0);
    ensure!(
        unit > 0.0 && unit.is_finite(),
        "PDFのページ倍率が無効です。"
    );
    let (width, height) = page.render_dimensions();
    let transform = Affine::scale(unit as f64) * page.initial_transform(true).to_kurbo();
    let first = collect(page, width * unit, height * unit, transform);
    if first.unsupported && !matches!(page.rotation(), hayro::hayro_syntax::page::Rotation::None) {
        let crop = page.intersected_crop_box().to_kurbo();
        let upright =
            Affine::scale(unit as f64) * Affine::new([1., 0., 0., -1., -crop.x0, crop.y1]);
        let mut alt = collect(
            page,
            crop.width() as f32 * unit,
            crop.height() as f32 * unit,
            upright,
        );
        if alt.runs.len() > first.runs.len() {
            alt.layout_to_display = transform * upright.inverse();
            return Ok(alt);
        }
    }
    Ok(first)
}

fn collect(page: &Page<'_>, width: f32, height: f32, transform: Affine) -> PageIr {
    let cache = hi::InterpreterCache::new();
    let settings = hi::InterpreterSettings {
        render_content: RenderContent::PAGE,
        ..super::fonts::interpret_settings()
    };
    let bounds = Rect::new(0., 0., width as f64, height as f64);
    let mut ctx = hi::Context::new(transform, bounds, &cache, page.xref(), settings);
    let mut device = Analysis {
        marks: Vec::new(),
        clips: vec![bounds],
        page: PageIr {
            width,
            height,
            page_to_layout: transform,
            layout_to_display: Affine::IDENTITY,
            runs: Vec::new(),
            obstacles: Vec::new(),
            unsupported: false,
        },
    };
    hi::interpret_page(page, &mut ctx, &mut device);
    device.page
}

struct Analysis {
    marks: Vec<Option<usize>>,
    clips: Vec<Rect>,
    page: PageIr,
}

impl Analysis {
    fn obstacle(&mut self, bounds: Rect) {
        let r = rect(bounds.intersect(*self.clips.last().unwrap()));
        if r.width >= 0. && r.height >= 0. && r.width.max(r.height) >= 4. {
            self.page.obstacles.push(r);
        }
    }
}

impl<'a> Device<'a> for Analysis {
    fn begin_marked_content(&mut self, tag: &[u8], _: Option<&hi::hayro_syntax::object::Dict<'_>>) {
        self.marks.push(
            tag.strip_prefix(b"MumoText")
                .and_then(|n| std::str::from_utf8(n).ok()?.parse().ok()),
        );
    }
    fn end_marked_content(&mut self) {
        self.marks.pop();
    }

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        let Some(id) = self.marks.last().copied().flatten() else {
            return;
        };
        if matches!(mode, DrawMode::Invisible) || self.page.runs.last().is_some_and(|r| r.id == id)
        {
            return;
        }
        let color = match props.paint {
            Paint::Color(c) => c.to_rgba().to_rgba8(),
            _ => return,
        };
        if color[3] == 0 {
            return;
        }
        let mut text = String::new();
        let mut glyphs = Vec::new();
        let mut bounds: Option<DocumentRect> = None;
        let mut size = 0.;
        let mut baseline = 0.;
        let mut math = false;
        let mut style = DocumentTypography::default();
        for g in run.glyphs() {
            let tr = props.transform * g.transform();
            let [a, b, c, d, _, _] = tr.as_coeffs();
            if a <= 0.0
                || b.abs() > a.abs() * 0.1
                || d >= 0.0
                || run.writing_mode() != hi::hayro_cmap::WritingMode::Horizontal
            {
                self.page.unsupported = true;
                return;
            }
            let width = match &**g {
                PdfGlyph::Outline(outline) => {
                    if glyphs.is_empty()
                        && let Some(data) = outline.font_data()
                    {
                        math = data
                            .postscript_name
                            .as_deref()
                            .is_some_and(super::layout::math_font);
                        style = DocumentTypography {
                            family: if data.is_monospace {
                                "monospace"
                            } else if data.is_serif {
                                "serif"
                            } else {
                                "sans-serif"
                            }
                            .into(),
                            weight: data.weight.unwrap_or(400) as u16,
                            italic: data.is_italic,
                        };
                    }
                    outline.advance_width()
                }
                PdfGlyph::Type3(g) => g.advance_width(),
            };
            let (Some(width), Some(unicode)) = (width, g.as_unicode()) else {
                self.page.unsupported = true;
                return;
            };
            let origin = tr * Point::ORIGIN;
            let em = (c.hypot(d) * 1000.) as f32;
            let end = tr * Point::new(width as f64, 0.);
            let r = DocumentRect {
                x: origin.x as f32,
                y: origin.y as f32 - em * 0.82,
                width: ((end.x - origin.x) as f32).max(em * 0.05),
                height: em * 1.04,
            };
            let center = (r.x + r.width / 2., r.y + r.height / 2.);
            // Partially clipped runs can contain text that should stay as a clipping resource.
            if !self
                .clips
                .last()
                .unwrap()
                .contains(Point::new(center.0 as f64, center.1 as f64))
            {
                return;
            }
            if glyphs.is_empty() {
                size = em;
                baseline = origin.y as f32;
            }
            bounds = Some(bounds.map_or(r, |all| all.union(r)));
            glyphs.push(Glyph {
                code: g.char_code(),
                advance: width,
                center,
            });
            match unicode {
                BfString::Char(c) => text.push(c),
                BfString::String(s) => text.push_str(&s),
            }
        }
        if let Some(bounds) = bounds
            && size > 0.
            && bounds.width.is_finite()
        {
            self.page.runs.push(Run {
                id,
                text,
                bounds,
                size,
                baseline,
                color,
                style,
                math,
                glyphs,
            });
        }
    }
    fn draw_image(&mut self, _: hi::Image<'a, '_>, p: hi::ImageDrawProps<'a>) {
        self.obstacle(p.transform.transform_rect_bbox(Rect::new(0., 0., 1., 1.)));
    }
    fn draw_path(&mut self, path: &BezPath, p: DrawProps<'a>, _: &DrawMode) {
        self.obstacle(p.transform.transform_rect_bbox(path.bounding_box()));
    }
    fn push_clip_path(&mut self, clip: &hi::ClipPath) {
        self.push_clip_rect(&clip.path.bounding_box());
    }
    fn push_clip_rect(&mut self, r: &Rect) {
        self.clips.push(self.clips.last().unwrap().intersect(*r));
    }
    fn pop_clip(&mut self) {
        if self.clips.len() > 1 {
            self.clips.pop();
        }
    }
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<hi::SoftMask<'a>>,
        _: hi::BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn pop_transparency_group(&mut self) {}
}
