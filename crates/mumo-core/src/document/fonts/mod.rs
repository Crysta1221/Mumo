//! Select embeddable fonts and shape translated text for PDF export.

mod cache;
mod resolver;

use super::DocumentTypography;
use anyhow::{Result, anyhow, ensure};
use cache::{note_font_cache_activity, ordered_faces, select_face};
use icu_segmenter::{GraphemeClusterSegmenter, GraphemeClusterSegmenterBorrowed};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock},
};

pub(super) use resolver::interpret_settings;

#[derive(Clone)]
pub(super) struct Font {
    pub krilla: krilla::text::Font,
    data: Arc<Vec<u8>>,
    index: u32,
}

pub(super) fn grapheme_segmenter() -> &'static GraphemeClusterSegmenterBorrowed<'static> {
    static SEGMENTER: OnceLock<GraphemeClusterSegmenterBorrowed<'static>> = OnceLock::new();
    SEGMENTER.get_or_init(GraphemeClusterSegmenter::new)
}

#[derive(Clone)]
pub(super) struct FontSet {
    chars: HashMap<char, usize>,
    fonts: Vec<Font>,
}

pub(super) struct FontMeasurer<'a> {
    set: &'a FontSet,
    faces: Vec<rustybuzz::Face<'a>>,
}

impl FontSet {
    pub fn select(text: &str, lang: &str, style: &DocumentTypography) -> Result<Self> {
        let faces = ordered_faces(lang, style);
        let mut set = FontSet {
            chars: HashMap::new(),
            fonts: Vec::new(),
        };
        let mut missing: HashSet<_> = text.chars().filter(|c| !c.is_control()).collect();
        for &id in faces.iter() {
            if missing.is_empty() {
                break;
            }
            let Some((covered, font)) = select_face(id, &missing) else {
                continue;
            };
            let idx = set.fonts.len();
            for c in covered {
                set.chars.insert(c, idx);
                missing.remove(&c);
            }
            set.fonts.push(font);
        }
        note_font_cache_activity();
        ensure!(
            missing.is_empty(),
            "訳文の文字「{}」を埋め込めるフォントが見つかりません。",
            missing.iter().take(8).collect::<String>()
        );
        if set.fonts.is_empty() {
            return Err(anyhow!("訳文が空です。"));
        }
        Ok(set)
    }
}

impl FontSet {
    pub fn measurer(&self) -> FontMeasurer<'_> {
        let faces = self
            .fonts
            .iter()
            .map(|font| {
                rustybuzz::Face::from_slice(&font.data, font.index)
                    .expect("validated font face must parse")
            })
            .collect();
        FontMeasurer { set: self, faces }
    }
}

impl<'a> FontMeasurer<'a> {
    fn measure_font(&self, index: usize, s: &str) -> f32 {
        let face = &self.faces[index];
        let mut buf = rustybuzz::UnicodeBuffer::new();
        buf.push_str(s);
        buf.guess_segment_properties();
        let glyphs = rustybuzz::shape(face, &[], buf);
        glyphs
            .glyph_positions()
            .iter()
            .map(|p| p.x_advance as f32)
            .sum::<f32>()
            / face.units_per_em() as f32
    }

    fn for_each_run<'s>(&self, s: &'s str, mut f: impl FnMut(&'a Font, &'s str, f32)) {
        let mut boundaries = grapheme_segmenter().segment_str(s);
        let mut start = boundaries.next().unwrap_or(0);
        let mut prior = 0;
        let mut group = start;
        for end in boundaries {
            let idx = s[start..end]
                .chars()
                .find_map(|c| self.set.chars.get(&c).copied())
                .unwrap_or(prior);
            if idx != prior && start > group {
                let part = &s[group..start];
                f(&self.set.fonts[prior], part, self.measure_font(prior, part));
                group = start;
            }
            start = end;
            prior = idx;
        }
        if group < s.len() {
            let part = &s[group..];
            f(&self.set.fonts[prior], part, self.measure_font(prior, part));
        }
    }

    pub fn runs<'s>(&self, s: &'s str) -> Vec<(&'a Font, &'s str, f32)> {
        let mut result = Vec::new();
        self.for_each_run(s, |font, part, width| result.push((font, part, width)));
        result
    }

    pub fn width(&self, s: &str) -> f32 {
        let mut total = 0.0;
        self.for_each_run(s, |_, _, width| total += width);
        total
    }
}
