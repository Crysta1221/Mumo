use std::sync::LazyLock;

use gpui_kit::{PathBuilder, Pixels, Point, Window, rgb};
use resvg::{
    tiny_skia::{Path, PathSegment},
    usvg::{Node, Paint, Tree},
};

use super::AvatarVariant;

pub(super) const VIEW_BOX_SIZE: f32 = 64.0;

pub(super) struct Artwork {
    layers: Vec<(Path, u32)>,
    pub(super) eye_color: u32,
    pub(super) eyes: [[f32; 2]; 2],
    pub(super) round_eyes: bool,
}

impl Artwork {
    pub(super) fn for_variant(variant: AvatarVariant) -> &'static Self {
        static ARTWORK: LazyLock<[Artwork; AvatarVariant::ALL.len()]> =
            LazyLock::new(|| AvatarVariant::ALL.map(Artwork::new));
        &ARTWORK[variant as usize]
    }

    fn new(variant: AvatarVariant) -> Self {
        // The 64×64 outlines, details and eye positions come from
        // backup/src/components/assistant-avatar.tsx. Keep the existing settings IDs.
        let (paths, eye_color, eyes, round_eyes) = match variant {
            AvatarVariant::Ghost => (
                r##"<path fill="#A1BBE9" d="M32 6.5C45.4 6.5 55 17.1 55 30.5V51C55 56.7 48.7 58.7 45.2 54.8L43.3 52.8C41.8 51.2 39.2 51.4 37.8 53.1L36.7 54.5C34.4 57.5 29.6 57.5 27.3 54.5L26.2 53.1C24.8 51.4 22.2 51.2 20.7 52.8L18.8 54.8C15.3 58.7 9 56.7 9 51V30.5C9 17.1 18.6 6.5 32 6.5Z"/>"##,
                0x263952,
                [[24.0, 32.0], [40.0, 32.0]],
                false,
            ),
            AvatarVariant::Cloud => (
                r##"<path fill="#B39BD9" d="M14 49C7 49 2.5 44 2.5 38C2.5 32.5 6.2 28 11.5 27C12.5 20.8 17.8 17.2 23.5 18C26.5 12 33.8 9.1 40 12C44.8 14.2 47.8 18.2 48.5 23C55.8 22.5 61.5 28 61.5 35C61.5 42.8 56.1 49 47.5 49Z"/>"##,
                0x402C5D,
                [[24.0, 34.0], [40.0, 34.0]],
                true,
            ),
            AvatarVariant::Blob => (
                r##"<path fill="#87B2E3" d="M35 5c3-2 6 0 6 4 0 7 4 11 8 16 4 5 7 9 7 15 0 11-10 18-24 18S8 50 8 39C8 26 19 15 35 5Z"/>"##,
                0x1D385C,
                [[25.0, 37.0], [41.0, 37.0]],
                false,
            ),
            AvatarVariant::Cat => (
                r##"<path fill="#7888E7" d="M30 10c2 0 4 .1 5 .2 6 .6 10 3 14 6.8l6 6a21 21 0 0 1 4.1 5.7C60.3 31.5 61 34 61 37c0 11-10 18-24 18-7 0-13-1-18-3l-9 4c-2 1-4-1-3-3l3-7C6 42 4 37 4 31 4 19 15 10 30 10Z"/>
<path fill="#B7C2FA" d="M35 10.2c6 .6 10 3 14 6.8l6 6a21 21 0 0 1 4.1 5.7H47c-7 0-12-4-12-11Z"/>"##,
                0x202850,
                [[24.5, 34.0], [40.5, 34.0]],
                false,
            ),
            AvatarVariant::Fox => (
                r##"<path fill="#DBAB6A" d="M21 7h17c3 0 7 1 9 4l8 8c2 2 3 5 3 8v14c0 9-7 16-16 16H21C12 57 6 51 6 42V22C6 13 12 7 21 7Z"/>
<path fill="#F3CF98" d="M14 19a7 7 0 0 1 7-7h9a1.5 1.5 0 0 1 0 3h-9a4 4 0 0 0-4 4 1.5 1.5 0 0 1-3 0Z"/>"##,
                0x422C22,
                [[23.5, 34.5], [40.5, 34.5]],
                false,
            ),
            AvatarVariant::Star => (
                r##"<path fill="#E9C76E" d="M28.8 6.4C30.1 3.9 33.9 3.9 35.2 6.4L42 19.8 56.9 22.1C59.7 22.5 60.9 26 58.8 28L48.1 38.5 50.5 53.3C51 56.1 48 58.2 45.5 56.9L32 50 18.5 56.9C16 58.2 13 56.1 13.5 53.3L15.9 38.5 5.2 28C3.1 26 4.3 22.5 7.1 22.1L22 19.8Z"/>"##,
                0x4D381F,
                [[24.0, 32.5], [40.0, 32.5]],
                true,
            ),
            AvatarVariant::Sprout => (
                r##"<path fill="#A8BF81" d="M19 13c5-9 21-9 26 0 10 0 16 8 13 18 5 9 0 19-11 20-7 8-22 8-30 0C6 50 1 40 6 31 3 21 9 13 19 13Z"/>"##,
                0x293A23,
                [[24.0, 33.0], [40.0, 33.0]],
                true,
            ),
            AvatarVariant::Orb => (
                r##"<path fill="#72B8B0" d="M29 9c13-4 27 5 30 17 5 18-7 27-22 29C20 57 5 51 5 39 5 25 16 13 29 9Z"/>"##,
                0x173C3E,
                [[26.0, 34.0], [42.0, 32.5]],
                false,
            ),
        };
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {VIEW_BOX_SIZE} {VIEW_BOX_SIZE}">{paths}</svg>"#
        );
        let tree = Tree::from_str(&svg, &Default::default(), &Default::default())
            .expect("valid assistant avatar SVG");
        let layers = tree
            .root()
            .children()
            .iter()
            .map(|node| {
                let Node::Path(path) = node else {
                    unreachable!("avatar artwork contains only paths");
                };
                let Some(Paint::Color(fill)) = path.fill().map(resvg::usvg::Fill::paint) else {
                    unreachable!("avatar paths use solid fills");
                };
                let color = u32::from_be_bytes([0, fill.red, fill.green, fill.blue]);
                (path.data().clone(), color)
            })
            .collect();
        Self {
            layers,
            eye_color,
            eyes,
            round_eyes,
        }
    }

    pub(super) fn paint(&self, map: impl Fn(f32, f32) -> Point<Pixels>, window: &mut Window) {
        for (path, fill) in &self.layers {
            let mut builder = PathBuilder::fill();
            let point = |p: resvg::tiny_skia::Point| map(p.x, p.y);
            for segment in path.segments() {
                match segment {
                    PathSegment::MoveTo(p) => builder.move_to(point(p)),
                    PathSegment::LineTo(p) => builder.line_to(point(p)),
                    PathSegment::QuadTo(control, end) => {
                        builder.curve_to(point(end), point(control))
                    }
                    PathSegment::CubicTo(a, b, end) => {
                        builder.cubic_bezier_to(point(end), point(a), point(b));
                    }
                    PathSegment::Close => builder.close(),
                }
            }
            if let Ok(path) = builder.build() {
                window.paint_path(path, rgb(*fill));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_saved_avatar_id_has_distinct_artwork() {
        let mut outlines = Vec::new();
        for variant in AvatarVariant::ALL {
            assert_eq!(AvatarVariant::from_id(variant.id()), variant);
            let artwork = Artwork::for_variant(variant);
            let expected_layers = if matches!(variant, AvatarVariant::Cat | AvatarVariant::Fox) {
                2
            } else {
                1
            };
            assert_eq!(artwork.layers.len(), expected_layers);
            let outline = &artwork.layers[0].0;
            assert!(!outlines.contains(&outline));
            outlines.push(outline);
        }
    }
}
