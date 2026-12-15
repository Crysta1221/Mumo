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
    let pixels = image::RgbaImage::from_fn(4, 2, |x, _| image::Rgba([10 * x as u8, 20, 90, 200]));
    let source = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
    let same = resample(source.clone(), (4, 2)).unwrap();
    assert!(Arc::ptr_eq(&source, &same));
    let reduced = resample(source, (2, 1)).unwrap();
    assert_eq!(
        reduced.as_bytes(0).unwrap(),
        &[5, 20, 90, 200, 25, 20, 90, 200]
    );
}

#[test]
fn probes_are_rate_limited_without_scheduling_duplicate_loads() {
    let now = Instant::now();
    let mut source = WallpaperSource {
        check_after: Some(now),
        ..WallpaperSource::default()
    };
    assert!(source.begin_probe(now));
    assert!(!source.begin_probe(now + IMAGE_CHECK_INTERVAL));
    source.end_probe(now);
    assert!(!source.begin_probe(now));
    assert!(source.begin_probe(now + IMAGE_CHECK_INTERVAL));
}

struct TestImage(PathBuf);

impl TestImage {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("mumo-wallpaper-{}.bmp", uuid::Uuid::new_v4())))
    }

    fn write(&self, width: u32) {
        image::RgbaImage::from_pixel(width, 3, image::Rgba([50, 60, 70, 255]))
            .save(&self.0)
            .unwrap();
    }
}

impl Drop for TestImage {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn a_missing_background_recovers_and_same_path_changes_are_detected() {
    let file = TestImage::new();
    assert!(matches!(
        probe_image(&file.0, None),
        ImageProbe::Unavailable
    ));
    file.write(5);
    let ImageProbe::Updated(first, image) = probe_image(&file.0, None) else {
        panic!("restored image should load");
    };
    assert_eq!(dimensions(&image), (5, 3));
    assert!(matches!(
        probe_image(&file.0, Some(first)),
        ImageProbe::Unchanged
    ));

    file.write(13);
    let ImageProbe::Updated(second, image) = probe_image(&file.0, Some(first)) else {
        panic!("same path with changed content should load");
    };
    assert_ne!(first, second);
    assert_eq!(dimensions(&image), (13, 3));
    assert!(first.decode(&file.0).is_none());
}

#[test]
fn explicit_reload_loads_an_image_even_when_the_version_has_not_changed() {
    let file = TestImage::new();
    file.write(3);
    let ImageProbe::Updated(first, image) = probe_image(&file.0, None) else {
        panic!("valid image should load");
    };
    assert!(matches!(
        probe_image(&file.0, Some(first)),
        ImageProbe::Unchanged
    ));
    // An explicit reload creates a new source slot and does not pass the previous version.
    let ImageProbe::Updated(version, reloaded) = probe_image(&file.0, None) else {
        panic!("forced probe should decode the same file");
    };
    assert_eq!(first, version);
    assert!(!Arc::ptr_eq(&image, &reloaded));
}
