use std::fmt::Write as _;

use ttf_parser::{Face, OutlineBuilder};

pub(super) fn load(path: &str) -> Option<Vec<u8>> {
    let (weight, glyph) = path.strip_suffix(".svg")?.split_once('/')?;
    let font: &[u8] = match weight {
        "regular" => include_bytes!("../../../../../assets/fonts/Phosphor.ttf"),
        "fill" => include_bytes!("../../../../../assets/fonts/Phosphor-Fill.ttf"),
        "bold" => include_bytes!("../../../../../assets/fonts/Phosphor-Bold.ttf"),
        "light" => include_bytes!("../../../../../assets/fonts/Phosphor-Light.ttf"),
        _ => return None,
    };
    let face = Face::parse(font, 0).ok()?;
    let id = face.glyph_index(char::from_u32(u32::from_str_radix(glyph, 16).ok()?)?)?;
    let em = face.units_per_em();
    let mut outline = SvgOutline {
        ascender: f32::from(face.ascender()),
        path: String::new(),
    };
    face.outline_glyph(id, &mut outline)?;
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {em} {em}"><path d="{}"/></svg>"#,
        outline.path,
    ).into_bytes())
}

struct SvgOutline {
    ascender: f32,
    path: String,
}

impl OutlineBuilder for SvgOutline {
    fn move_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.path, "M{x} {} ", self.ascender - y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.path, "L{x} {} ", self.ascender - y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let _ = write!(
            self.path,
            "Q{x1} {} {x} {} ",
            self.ascender - y1,
            self.ascender - y
        );
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let _ = write!(
            self.path,
            "C{x1} {} {x2} {} {x} {} ",
            self.ascender - y1,
            self.ascender - y2,
            self.ascender - y
        );
    }

    fn close(&mut self) {
        self.path.push('Z');
    }
}

#[cfg(test)]
mod tests;
