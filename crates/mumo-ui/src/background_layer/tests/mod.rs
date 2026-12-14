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
