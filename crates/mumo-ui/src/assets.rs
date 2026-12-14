use std::{
    borrow::Cow,
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use gpui_kit::{
    App, AssetSource, Div, Hsla, ParentElement, RenderImage, Result, SharedString, Styled, Svg,
    TimedTransformation, Transformation, TransformationMatrix, canvas, div, px, radians, svg,
};
use resvg::tiny_skia;
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../assets/"]
#[include = "flags/*.svg"]
#[include = "fonts/Figtree-*.ttf"]
#[exclude = "fonts/Figtree-Variable.ttf"]
#[include = "icons/app-128.png"]
#[include = "icons/rotating/*.svg"]
#[include = "logos/*.svg"]
pub struct MumoAssets;

impl AssetSource for MumoAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(path) = path.strip_prefix("icons/phosphor/") {
            return Ok(phosphor::load(path).map(Cow::Owned));
        }
        Ok(Self::get(path).map(|asset| asset.data))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Self::iter()
            .filter(|name| name.starts_with(path))
            .map(|name| SharedString::from(name.into_owned()))
            .collect())
    }
}

pub fn add_fonts(cx: &App) -> Result<()> {
    cx.text_system().add_fonts(
        MumoAssets::iter()
            // Static instances let native font matching select the same weights as CSS.
            .filter(|name| {
                name.starts_with("fonts/Figtree-") && name != "fonts/Figtree-Variable.ttf"
            })
            .filter_map(|name| MumoAssets::get(&name).map(|file| file.data))
            .collect(),
    )
}

include!(concat!(env!("OUT_DIR"), "/phosphor.rs"));
mod phosphor;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PhosphorWeight {
    #[default]
    Regular,
    Fill,
    Bold,
    Light,
}

impl PhosphorWeight {
    const fn asset_name(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Fill => "fill",
            Self::Bold => "bold",
            Self::Light => "light",
        }
    }
}

pub fn icon(symbol: PhosphorIcon, size: f32) -> Div {
    icon_weighted(symbol, size, PhosphorWeight::Regular)
}

pub fn icon_weighted(symbol: PhosphorIcon, size: f32, weight: PhosphorWeight) -> Div {
    let path = SharedString::from(format!(
        "icons/phosphor/{}/{:x}.svg",
        weight.asset_name(),
        u32::from(symbol.glyph()),
    ));
    div().w(px(size)).h(px(size)).flex_shrink_0().child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                let _ = window.paint_svg(
                    bounds,
                    path.clone(),
                    None,
                    TransformationMatrix::default(),
                    window.text_style().color,
                    cx,
                );
            },
        )
        .size_full(),
    )
}

pub fn mono_logo_svg(path: &'static str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(path)
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .text_color(color)
}

pub fn rotating_svg(name: &'static str, size: f32, angle_radians: f32, color: Hsla) -> Svg {
    let asset_path: SharedString = format!("icons/rotating/{name}.svg").into();
    let mut element = svg()
        .path(asset_path)
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .text_color(color);
    if angle_radians.abs() > 1e-4 {
        element = element.with_transformation(Transformation::rotate(radians(angle_radians)));
    }
    element
}

pub fn spinning_svg(name: &'static str, size: f32, period_ms: u64, color: Hsla) -> Svg {
    let asset_path: SharedString = format!("icons/rotating/{name}.svg").into();
    svg()
        .path(asset_path)
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .text_color(color)
        .with_timed_transformation(TimedTransformation::rotation(
            Duration::from_millis(period_ms),
            Transformation::default(),
        ))
}

/// Rasterize an embedded SVG into a straight-alpha BGRA `RenderImage` for `img(...)`.
pub fn rasterize_svg(bytes: &[u8], width: u32, height: u32) -> Option<Arc<RenderImage>> {
    if width == 0 || height == 0 {
        return None;
    }
    let tree =
        resvg::usvg::Tree::from_data(bytes, &resvg::usvg::Options::default(), &Default::default())
            .ok()?;
    let tree_size = tree.size();
    if tree_size.width() <= 0.0 || tree_size.height() <= 0.0 {
        return None;
    }
    let scale_x = width as f32 / tree_size.width();
    let scale_y = height as f32 / tree_size.height();
    let fit = scale_x.min(scale_y);
    let dx = (width as f32 - tree_size.width() * fit) * 0.5;
    let dy = (height as f32 - tree_size.height() * fit) * 0.5;
    let transform = tiny_skia::Transform::from_scale(fit, fit).post_translate(dx, dy);
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let mut data = pixmap.take();
    // tiny-skia outputs premultiplied RGBA; GPUI RenderImage expects straight BGRA.
    for pixel in data.as_chunks_mut::<4>().0 {
        let a = pixel[3];
        if a > 0 && a < 255 {
            let unpremul = 255.0 / f32::from(a);
            pixel[0] = ((f32::from(pixel[0]) * unpremul).round() as u16).min(255) as u8;
            pixel[1] = ((f32::from(pixel[1]) * unpremul).round() as u16).min(255) as u8;
            pixel[2] = ((f32::from(pixel[2]) * unpremul).round() as u16).min(255) as u8;
        }
        pixel.swap(0, 2);
    }
    let rgba = image::RgbaImage::from_raw(width, height, data)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(rgba)])))
}

type SvgImageCache = OnceLock<Mutex<HashMap<(String, u32), Option<Arc<RenderImage>>>>>;

fn svg_asset_image(
    cache: &SvgImageCache,
    asset_path: String,
    size_px: u32,
) -> Option<Arc<RenderImage>> {
    let target_px = size_px.max(16);
    let map = cache.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = map.lock()
        && let Some(cached) = guard.get(&(asset_path.clone(), target_px))
    {
        return cached.clone();
    }
    let image = MumoAssets::get(&asset_path)
        .and_then(|file| rasterize_svg(file.data.as_ref(), target_px, target_px));
    if let Ok(mut guard) = map.lock() {
        guard.insert((asset_path, target_px), image.clone());
    }
    image
}

pub fn flag_image(flag_code: &str, size_px: u32) -> Option<Arc<RenderImage>> {
    static CACHE: SvgImageCache = OnceLock::new();
    let trimmed = flag_code.trim();
    if trimmed.is_empty() {
        return None;
    }
    svg_asset_image(&CACHE, format!("flags/{trimmed}.svg"), size_px)
}

pub fn color_logo_image(id: &str, size_px: u32) -> Option<Arc<RenderImage>> {
    static CACHE: SvgImageCache = OnceLock::new();
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return None;
    }
    svg_asset_image(&CACHE, format!("logos/{trimmed}.svg"), size_px)
}

pub fn app_icon_image() -> Option<Arc<RenderImage>> {
    static CACHE: OnceLock<Option<Arc<RenderImage>>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let file = MumoAssets::get("icons/app-128.png")?;
            let dyn_image = image::load_from_memory(file.data.as_ref()).ok()?;
            let mut rgba = dyn_image.into_rgba8();
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            Some(Arc::new(RenderImage::new(vec![image::Frame::new(rgba)])))
        })
        .clone()
}

pub(crate) fn decode_file_image(path: &Path) -> Option<Arc<RenderImage>> {
    const MAX_BG_DIM: u32 = 2560;
    mumo_core::theme::background_image::read(path)
        .ok()
        .and_then(|bytes| image::load_from_memory(&bytes).ok())
        .map(|dyn_image| {
            let dyn_image = if dyn_image.width() > MAX_BG_DIM || dyn_image.height() > MAX_BG_DIM {
                dyn_image.resize(
                    MAX_BG_DIM,
                    MAX_BG_DIM,
                    image::imageops::FilterType::Triangle,
                )
            } else {
                dyn_image
            };
            let mut rgba = dyn_image.into_rgba8();
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]))
        })
}
