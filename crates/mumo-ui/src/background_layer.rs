use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, SystemTime},
};

use gpui_kit::{
    AnyElement, App, Bounds, Corners, IntoElement, ObjectFit, ParentElement, Pixels, RenderImage,
    Styled, StyledImage as _, Task, Window, canvas, div, img, point, px, size,
};
use mumo_core::{storage::SettingsFile, theme::background_image::BackgroundImageMode};
use serde_json::Value;

use crate::assets::decode_file_image;

const DEFAULT_OPACITY: f32 = 0.15;

#[derive(PartialEq, Eq)]
struct ImageKey {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
}

/// Retains only the decoded image currently used by the workspace.
#[derive(Default)]
pub(crate) struct BackgroundLayer {
    current: Option<(ImageKey, Option<Wallpaper>)>,
}

impl BackgroundLayer {
    pub(crate) fn render(
        &mut self,
        settings: &SettingsFile,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let opacity = settings
            .extra
            .get("backgroundImageOpacity")
            .and_then(Value::as_f64)
            .unwrap_or(f64::from(DEFAULT_OPACITY))
            .clamp(0.0, 1.0) as f32;
        let enabled = settings
            .extra
            .get("backgroundImageEnabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let key = if enabled && opacity > 0.001 {
            settings
                .extra
                .get("backgroundImage")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|path| !path.is_empty())
                .map(Path::new)
                .and_then(|path| {
                    let metadata = std::fs::metadata(path).ok()?;
                    Some(ImageKey {
                        path: path.into(),
                        modified: metadata.modified().ok(),
                        len: metadata.len(),
                    })
                })
        } else {
            None
        };
        if self.current.as_ref().map(|(key, _)| key) != key.as_ref() {
            if let Some((_, Some(image))) = self.current.take() {
                cx.drop_image(image.pixels.borrow().clone(), Some(window));
            }
            self.current = key.map(|key| {
                let image = decode_file_image(&key.path).map(Wallpaper::new);
                (key, image)
            });
        }
        let (key, wallpaper) = self.current.as_mut()?;
        let wallpaper = wallpaper.as_mut()?;
        let mode = match settings
            .extra
            .get("backgroundImageMode")
            .and_then(Value::as_str)
        {
            Some("contain") => BackgroundImageMode::Contain,
            Some("repeat") => BackgroundImageMode::Repeat,
            _ => BackgroundImageMode::Cover,
        };
        let viewport = window.viewport_size();
        let scale = window.scale_factor();
        let bounds = (
            (f32::from(viewport.width) * scale).ceil() as u32,
            (f32::from(viewport.height) * scale).ceil() as u32,
        );
        wallpaper.fit(
            &key.path,
            fitted_size(wallpaper.original, bounds, mode),
            window,
            cx,
        );
        Some(image_layer(
            mode,
            wallpaper.pixels.borrow().clone(),
            wallpaper.original,
            opacity,
        ))
    }
}

type Dimensions = (u32, u32);

struct Wallpaper {
    original: Dimensions,
    requested: Dimensions,
    pixels: Rc<RefCell<Arc<RenderImage>>>,
    resize: Option<Task<()>>,
}

impl Wallpaper {
    fn new(image: Arc<RenderImage>) -> Self {
        let original = dimensions(&image);
        Self {
            original,
            requested: original,
            pixels: Rc::new(RefCell::new(image)),
            resize: None,
        }
    }

    fn fit(&mut self, path: &Path, target: Dimensions, window: &Window, cx: &App) {
        if target == self.requested {
            return;
        }
        self.requested = target;
        // Dropping the task cancels the previous request during a resize or DPI change.
        self.resize = None;
        let current = self.pixels.borrow();
        if dimensions(&current) == target {
            return;
        }

        // Never resample a reduced copy. Only the initial fit can reuse the decoded source.
        let source = (dimensions(&current) == self.original).then(|| current.clone());
        let path = path.to_owned();
        let pixels = self.pixels.clone();
        self.resize = Some(window.spawn(cx, async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move {
                    let source = source.or_else(|| decode_file_image(&path))?;
                    resample(source, target)
                })
                .await;
            if let Some(image) = result {
                let _ = cx.update(|window, cx| {
                    cx.drop_image(pixels.replace(image), Some(window));
                    window.refresh();
                });
            }
        }));
    }
}

fn dimensions(image: &RenderImage) -> Dimensions {
    let size = image.size(0);
    (size.width.into(), size.height.into())
}

fn fitted_size(
    original: Dimensions,
    viewport: Dimensions,
    mode: BackgroundImageMode,
) -> Dimensions {
    let (w, h) = original;
    let (vw, vh) = viewport;
    if vw == 0 || vh == 0 || mode == BackgroundImageMode::Repeat {
        return original;
    }
    let x = f64::from(vw) / f64::from(w);
    let y = f64::from(vh) / f64::from(h);
    let scale = if mode == BackgroundImageMode::Cover {
        x.max(y)
    } else {
        x.min(y)
    };
    if scale >= 1.0 {
        return original;
    }
    (
        (f64::from(w) * scale).ceil() as u32,
        (f64::from(h) * scale).ceil() as u32,
    )
}

fn resample(image: Arc<RenderImage>, target: Dimensions) -> Option<Arc<RenderImage>> {
    let (w, h) = dimensions(&image);
    if (w, h) == target {
        return Some(image);
    }
    // Sample BGRA channels independently at pixel centers, without a float image buffer.
    let source = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(w, h, image.as_bytes(0)?)?;
    let (width, height) = target;
    let pixels = image::RgbaImage::from_fn(width, height, |x, y| {
        let u = (x as f32 + 0.5) / width as f32;
        let v = (y as f32 + 0.5) / height as f32;
        image::imageops::sample_bilinear(&source, u, v).expect("pixel centers are in bounds")
    });
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

fn image_layer(
    mode: BackgroundImageMode,
    image: Arc<RenderImage>,
    original: Dimensions,
    opacity: f32,
) -> AnyElement {
    let content: AnyElement = match mode {
        BackgroundImageMode::Cover | BackgroundImageMode::Contain => {
            let fit = if matches!(mode, BackgroundImageMode::Contain) {
                ObjectFit::Contain
            } else {
                ObjectFit::Cover
            };
            img(image).size_full().object_fit(fit).into_any_element()
        }
        BackgroundImageMode::Repeat => {
            // Keep the tile geometry stable while restoring full resolution.
            let tile_w = original.0 as f32;
            let tile_h = original.1 as f32;
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    let max_x = f32::from(bounds.origin.x + bounds.size.width);
                    let max_y = f32::from(bounds.origin.y + bounds.size.height);
                    let start_x = f32::from(bounds.origin.x);
                    let start_y = f32::from(bounds.origin.y);
                    // Cap iterations to prevent pathological allocations on tiny 1px tiles.
                    let mut y = start_y;
                    let mut rows = 0usize;
                    while y < max_y && rows < 256 {
                        let mut x = start_x;
                        let mut cols = 0usize;
                        while x < max_x && cols < 256 {
                            let tile_bounds =
                                Bounds::new(point(px(x), px(y)), size(px(tile_w), px(tile_h)));
                            let _ = window.paint_image(
                                bounds,
                                tile_bounds,
                                Corners::default(),
                                image.clone(),
                                0,
                                false,
                            );
                            x += tile_w;
                            cols += 1;
                        }
                        y += tile_h;
                        rows += 1;
                    }
                },
            )
            .size_full()
            .into_any_element()
        }
    };

    div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .opacity(opacity)
        .child(content)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use BackgroundImageMode::{Contain, Cover, Repeat};

    #[test]
    fn fits_to_device_pixels_without_losing_the_cropped_edges() {
        let source = (2520, 1440);
        assert_eq!(fitted_size(source, (1440, 960), Cover), (1680, 960));
        assert_eq!(fitted_size(source, (1440, 960), Contain), (1440, 823));
        assert_eq!(fitted_size((1440, 2520), (960, 1440), Cover), (960, 1680));
        assert_eq!(fitted_size((1440, 2520), (960, 1440), Contain), (823, 1440));
    }

    #[test]
    fn preserves_tiles_and_never_enlarges_or_creates_empty_images() {
        let source = (1920, 1080);
        assert_eq!(fitted_size(source, (900, 600), Repeat), source);
        assert_eq!(fitted_size(source, (3840, 2160), Contain), source);
        assert_eq!(fitted_size(source, (1280, 1440), Cover), source);
        assert_eq!(fitted_size(source, (0, 100), Cover), source);
        assert_eq!(fitted_size((1, 2560), (800, 600), Contain), (1, 600));
    }

    #[test]
    fn samples_bgra_at_pixel_centers_and_reuses_full_size_images() {
        let pixels =
            image::RgbaImage::from_fn(4, 2, |x, _| image::Rgba([10 * x as u8, 20, 90, 200]));
        let source = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
        let same = resample(source.clone(), (4, 2)).unwrap();
        assert!(Arc::ptr_eq(&source, &same));
        let reduced = resample(source, (2, 1)).unwrap();
        assert_eq!(
            reduced.as_bytes(0).unwrap(),
            &[5, 20, 90, 200, 25, 20, 90, 200]
        );
    }
}
