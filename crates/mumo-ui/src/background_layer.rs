use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use gpui_kit::{
    AnyElement, App, Bounds, Corners, IntoElement, ObjectFit, ParentElement, Pixels, RenderImage,
    Styled, StyledImage as _, Task, Window, canvas, div, img, point, px, size,
};
use mumo_core::{storage::SettingsFile, theme::background_image::BackgroundImageMode};
use serde_json::Value;

use crate::assets::decode_file_image;

const DEFAULT_OPACITY: f32 = 0.15;
const IMAGE_CHECK_INTERVAL: Duration = Duration::from_secs(15);
const INITIAL_RETRY_DELAY: Duration = Duration::from_secs(2);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct ImageVersion {
    modified: Option<SystemTime>,
    len: u64,
}

impl ImageVersion {
    fn read(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        metadata.is_file().then(|| Self {
            modified: metadata.modified().ok(),
            len: metadata.len(),
        })
    }

    fn decode(self, path: &Path) -> Option<Arc<RenderImage>> {
        let image = decode_file_image(path)?;
        // The file can be replaced while the background task is reading it.
        (Self::read(path) == Some(self)).then_some(image)
    }
}

enum ImageProbe {
    Unchanged,
    Updated(ImageVersion, Arc<RenderImage>),
    Unavailable,
}

fn probe_image(path: &Path, loaded: Option<ImageVersion>) -> ImageProbe {
    let Some(version) = ImageVersion::read(path) else {
        return ImageProbe::Unavailable;
    };
    if Some(version) == loaded {
        return ImageProbe::Unchanged;
    }
    match version.decode(path) {
        Some(image) => ImageProbe::Updated(version, image),
        None => ImageProbe::Unavailable,
    }
}

#[derive(Default)]
struct WallpaperSource {
    wallpaper: Option<Wallpaper>,
    loaded: Option<ImageVersion>,
    // None while the background probe (including any delayed retry) is running.
    check_after: Option<Instant>,
}

impl WallpaperSource {
    fn begin_probe(&mut self, now: Instant) -> bool {
        if self
            .check_after
            .is_some_and(|check_after| now >= check_after)
        {
            self.check_after = None;
            true
        } else {
            false
        }
    }

    fn end_probe(&mut self, now: Instant) {
        self.check_after = Some(now + IMAGE_CHECK_INTERVAL);
    }
}

/// Retains only the decoded image currently used by the workspace.
#[derive(Default)]
pub(crate) struct BackgroundLayer {
    path: Option<PathBuf>,
    source: Rc<RefCell<WallpaperSource>>,
    load: Option<Task<()>>,
    reload_requested: bool,
}

impl BackgroundLayer {
    pub(crate) fn reload(&mut self) {
        self.reload_requested = true;
    }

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
        let path = if enabled && opacity > 0.001 {
            settings
                .extra
                .get("backgroundImage")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
        } else {
            None
        };
        let reload = std::mem::take(&mut self.reload_requested);
        let path_changed = self.path != path;
        if path_changed || reload {
            // Cancel the previous load and give the replacement its own result slot.
            self.load = None;
            let wallpaper = self.source.borrow_mut().wallpaper.take();
            let wallpaper = if path_changed {
                if let Some(old) = wallpaper {
                    cx.drop_image(old.pixels.borrow().clone(), Some(window));
                }
                None
            } else {
                // Reselecting the same file refreshes it without blanking a usable image.
                wallpaper
            };
            self.path = path;
            self.source = Rc::new(RefCell::new(WallpaperSource {
                wallpaper,
                loaded: None,
                check_after: Some(Instant::now()),
            }));
        }
        let path = self.path.as_deref()?;
        let mut source = self.source.borrow_mut();
        if source.begin_probe(Instant::now()) {
            self.load = Some(spawn_image_probe(
                path.to_owned(),
                source.loaded,
                self.source.clone(),
                window,
                cx,
            ));
        }
        let wallpaper = source.wallpaper.as_mut()?;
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
            path,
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

fn spawn_image_probe(
    path: PathBuf,
    mut loaded: Option<ImageVersion>,
    source: Rc<RefCell<WallpaperSource>>,
    window: &Window,
    cx: &App,
) -> Task<()> {
    window.spawn(cx, async move |cx| {
        let mut retry_delay = INITIAL_RETRY_DELAY;
        loop {
            let path = path.clone();
            let probe = cx
                .background_executor()
                .spawn(async move { probe_image(&path, loaded) })
                .await;
            match probe {
                ImageProbe::Unavailable => {
                    // Keep the last good image and retry without refreshing the UI.
                    loaded = None;
                    cx.background_executor().timer(retry_delay).await;
                    retry_delay = (retry_delay * 2).min(MAX_RETRY_DELAY);
                }
                ImageProbe::Unchanged => {
                    source.borrow_mut().end_probe(Instant::now());
                    break;
                }
                ImageProbe::Updated(version, image) => {
                    let _ = cx.update(|window, cx| {
                        let mut source = source.borrow_mut();
                        source.loaded = Some(version);
                        source.end_probe(Instant::now());
                        let old = source.wallpaper.replace(Wallpaper::new(version, image));
                        if let Some(old) = old {
                            cx.drop_image(old.pixels.borrow().clone(), Some(window));
                        }
                        window.refresh();
                    });
                    break;
                }
            }
        }
    })
}

type Dimensions = (u32, u32);

struct Wallpaper {
    version: ImageVersion,
    original: Dimensions,
    requested: Dimensions,
    pixels: Rc<RefCell<Arc<RenderImage>>>,
    resize: Option<Task<()>>,
}

impl Wallpaper {
    fn new(version: ImageVersion, image: Arc<RenderImage>) -> Self {
        let original = dimensions(&image);
        Self {
            version,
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
        let version = self.version;
        let pixels = self.pixels.clone();
        self.resize = Some(window.spawn(cx, async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move {
                    let source = source.or_else(|| {
                        (ImageVersion::read(&path) == Some(version))
                            .then(|| version.decode(&path))
                            .flatten()
                    })?;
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
mod tests;
