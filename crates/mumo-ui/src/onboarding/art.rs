//! Fixed illustrations, rasterized once on first use.
use std::sync::{Arc, OnceLock};

use gpui_kit::{Div, ParentElement, RenderImage, Styled, div, img, px};

use crate::assets::rasterize_svg;

#[derive(Clone, Copy)]
pub(super) enum OnboardingArt {
    Welcome,
    Language,
    Appearance,
    Provider,
    Models,
    Snapshot,
    Confirm,
    Complete,
    Setup,
    RequiredFailure,
    OptionalFailure,
    AuthFailure,
    EmptyModels,
}

impl OnboardingArt {
    fn image(self) -> (Option<Arc<RenderImage>>, f32, f32) {
        macro_rules! asset {
            ($name:literal, $w:literal, $h:literal) => {{
                static IMAGE: OnceLock<Option<Arc<RenderImage>>> = OnceLock::new();
                let image = IMAGE.get_or_init(|| {
                    let bytes =
                        include_bytes!(concat!("../../../../assets/onboarding/", $name, ".svg"));
                    rasterize_svg(bytes, $w * 2, $h * 2)
                });
                (image.clone(), $w as f32, $h as f32)
            }};
        }
        match self {
            Self::Welcome => asset!("welcome", 68, 68),
            Self::Language => asset!("language", 260, 136),
            Self::Appearance => asset!("appearance", 260, 136),
            Self::Provider => asset!("provider", 360, 168),
            Self::Models => asset!("model", 260, 136),
            Self::Snapshot => asset!("snapshot", 260, 136),
            Self::Confirm => asset!("confirm", 216, 155),
            Self::Complete => asset!("complete", 216, 155),
            Self::Setup => asset!("setup", 216, 155),
            Self::RequiredFailure => asset!("required", 216, 155),
            Self::OptionalFailure => asset!("optional", 216, 155),
            Self::AuthFailure => asset!("auth", 36, 36),
            Self::EmptyModels => asset!("empty", 36, 36),
        }
    }
}

pub(super) fn render_art(kind: OnboardingArt) -> Div {
    render_art_in_slot(kind, 156.)
}

pub(super) fn render_art_in_slot(kind: OnboardingArt, height: f32) -> Div {
    let (image, w, h) = kind.image();
    let scale = (height / h).min(1.);
    div()
        .flex()
        .justify_center()
        .children(image.map(|image| img(image).w(px(w * scale)).h(px(h * scale)).flex_shrink_0()))
}

#[test]
fn illustrations_are_cached() {
    use OnboardingArt::*;
    for art in [
        Welcome,
        Language,
        Appearance,
        Provider,
        Models,
        Snapshot,
        Confirm,
        Complete,
        Setup,
        RequiredFailure,
        OptionalFailure,
        AuthFailure,
        EmptyModels,
    ] {
        let image = art.image().0.unwrap();
        assert!(Arc::ptr_eq(&image, &art.image().0.unwrap()));
    }
}
