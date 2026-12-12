use super::DocumentTypography;
use anyhow::{Result, anyhow, ensure};
use fontdb::{Database, Style};
use icu_segmenter::{GraphemeClusterSegmenter, GraphemeClusterSegmenterBorrowed};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock, RwLock},
    time::{Duration, Instant},
};

const FONT_CACHE_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub(super) struct Font {
    pub krilla: krilla::text::Font,
    data: Arc<Vec<u8>>,
    index: u32,
}

type CachedFontBytes = Option<(Arc<Vec<u8>>, u32)>;

#[derive(Default)]
struct GlobalFontCache {
    bytes: HashMap<fontdb::ID, CachedFontBytes>,
    embeddable: HashMap<fontdb::ID, Option<Font>>,
    face_order: HashMap<(String, DocumentTypography), Arc<Vec<fontdb::ID>>>,
    last_used: Option<Instant>,
    sweep_scheduled: bool,
}

fn global_cache() -> &'static RwLock<GlobalFontCache> {
    static CACHE: OnceLock<RwLock<GlobalFontCache>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(GlobalFontCache::default()))
}

fn evict_font_bytes_if_idle(timeout: Duration) -> bool {
    let mut guard = global_cache().write().unwrap_or_else(|e| e.into_inner());
    let Some(last) = guard.last_used else {
        guard.sweep_scheduled = false;
        return true;
    };
    if Instant::now().saturating_duration_since(last) >= timeout {
        guard.bytes.clear();
        guard.bytes.shrink_to_fit();
        guard.embeddable.clear();
        guard.embeddable.shrink_to_fit();
        guard.last_used = None;
        guard.sweep_scheduled = false;
        true
    } else {
        false
    }
}

fn note_font_cache_activity() {
    let mut guard = global_cache().write().unwrap_or_else(|e| e.into_inner());
    if guard.bytes.is_empty() && guard.embeddable.is_empty() {
        return;
    }
    guard.last_used = Some(Instant::now());
    if !guard.sweep_scheduled {
        guard.sweep_scheduled = true;
        drop(guard);
        let _ = std::thread::Builder::new()
            .name("pdf-font-cache-evict".into())
            .spawn(|| loop {
                let wait = {
                    let guard = global_cache().read().unwrap_or_else(|e| e.into_inner());
                    match guard.last_used {
                        Some(last) => FONT_CACHE_IDLE_TIMEOUT
                            .saturating_sub(Instant::now().saturating_duration_since(last)),
                        None => Duration::ZERO,
                    }
                };
                if !wait.is_zero() {
                    std::thread::sleep(wait);
                }
                if evict_font_bytes_if_idle(FONT_CACHE_IDLE_TIMEOUT) {
                    break;
                }
            });
    }
}

fn font_bytes(id: fontdb::ID) -> Option<(Arc<Vec<u8>>, u32)> {
    {
        let guard = global_cache().read().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = guard.bytes.get(&id) {
            let hit = cached.clone();
            drop(guard);
            note_font_cache_activity();
            return hit;
        }
        if let Some(Some(font)) = guard.embeddable.get(&id) {
            let hit = Some((font.data.clone(), font.index));
            drop(guard);
            note_font_cache_activity();
            return hit;
        }
    }
    let loaded = database().with_face_data(id, |b, i| (Arc::new(b.to_vec()), i));
    global_cache()
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .bytes
        .entry(id)
        .or_insert_with(|| loaded.clone());
    note_font_cache_activity();
    loaded
}

pub(super) struct FontCache;

#[derive(Clone)]
pub(super) struct FontSet {
    chars: HashMap<char, usize>,
    fonts: Vec<Font>,
}

pub(super) struct FontMeasurer<'a> {
    set: &'a FontSet,
    faces: Vec<rustybuzz::Face<'a>>,
    graphemes: GraphemeClusterSegmenterBorrowed<'static>,
}

impl FontCache {
    pub fn select(
        &mut self,
        text: &str,
        lang: &str,
        style: &DocumentTypography,
    ) -> Result<FontSet> {
        let db = database();
        let faces = {
            let key = (lang.to_owned(), style.clone());
            let cached = global_cache()
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .face_order
                .get(&key)
                .cloned();
            match cached {
                Some(faces) => faces,
                None => {
                    let computed = Arc::new(sorted_faces(db, lang, style));
                    global_cache()
                        .write()
                        .unwrap_or_else(|e| e.into_inner())
                        .face_order
                        .entry(key)
                        .or_insert_with(|| computed.clone())
                        .clone()
                }
            }
        };
        let mut set = FontSet {
            chars: HashMap::new(),
            fonts: Vec::new(),
        };
        let mut missing: HashSet<_> = text.chars().filter(|c| !c.is_control()).collect();
        let find_covered = |data: &[u8], index, missing: &HashSet<char>| {
            let face = ttf_parser::Face::parse(data, index).ok()?;
            if !face.is_outline_embedding_allowed()
                || !face.is_subsetting_allowed()
                || face.permissions() == Some(ttf_parser::Permissions::Restricted)
            {
                return None;
            }
            Some(
                missing
                    .iter()
                    .copied()
                    .filter(|c| face.glyph_index(*c).is_some())
                    .collect::<Vec<_>>(),
            )
        };
        for &id in faces.iter() {
            if missing.is_empty() {
                break;
            }
            let (cached, cached_bytes) = {
                let guard = global_cache().read().unwrap_or_else(|e| e.into_inner());
                (
                    guard.embeddable.get(&id).cloned(),
                    guard.bytes.get(&id).cloned(),
                )
            };
            let build_font = |data: Arc<Vec<u8>>, index: u32, covered: Vec<char>| {
                let Some(krilla) = krilla::text::Font::new(data.clone().into(), index) else {
                    return Err(());
                };
                if rustybuzz::Face::from_slice(&data, index).is_none() {
                    return Err(());
                }
                Ok(Some((
                    covered,
                    Font {
                        data,
                        index,
                        krilla,
                    },
                )))
            };
            let (covered, font) = match cached {
                Some(None) => continue,
                Some(Some(font)) => {
                    let covered = find_covered(&font.data, font.index, &missing).unwrap_or_default();
                    if covered.is_empty() {
                        continue;
                    }
                    (covered, font)
                }
                None => {
                    let scanned = match cached_bytes {
                        Some(None) => Err(()),
                        Some(Some((data, index))) => match find_covered(&data, index, &missing) {
                            None => Err(()),
                            Some(covered) if covered.is_empty() => Ok(None),
                            Some(covered) => build_font(data, index, covered),
                        },
                        None => db
                            .with_face_data(id, |data, index| {
                                let Some(covered) = find_covered(data, index, &missing) else {
                                    return Err(());
                                };
                                if covered.is_empty() {
                                    return Ok(None);
                                }
                                build_font(Arc::new(data.to_vec()), index, covered)
                            })
                            .unwrap_or(Err(())),
                    };
                    match scanned {
                        Err(()) => {
                            global_cache()
                                .write()
                                .unwrap_or_else(|e| e.into_inner())
                                .embeddable
                                .entry(id)
                                .or_insert(None);
                            continue;
                        }
                        Ok(None) => continue,
                        Ok(Some((covered, font))) => {
                            let mut guard = global_cache()
                                .write()
                                .unwrap_or_else(|e| e.into_inner());
                            guard
                                .embeddable
                                .entry(id)
                                .or_insert_with(|| Some(font.clone()));
                            guard
                                .bytes
                                .entry(id)
                                .or_insert_with(|| Some((font.data.clone(), font.index)));
                            (covered, font)
                        }
                    }
                }
            };
            let idx = set.fonts.len();
            for c in covered {
                set.chars.insert(c, idx);
                missing.remove(&c);
            }
            set.fonts.push(font);
        }
        ensure!(
            missing.is_empty(),
            "訳文の文字「{}」を埋め込めるフォントが見つかりません。",
            missing.iter().take(8).collect::<String>()
        );
        note_font_cache_activity();
        if set.fonts.is_empty() {
            return Err(anyhow!("訳文が空です。"));
        }
        Ok(set)
    }
}

fn sorted_faces(db: &Database, lang: &str, style: &DocumentTypography) -> Vec<fontdb::ID> {
    let preferred: &[&str] = match (lang, style.family.as_str()) {
        ("ja", "serif") => &["Yu Mincho", "MS Mincho", "Noto Serif CJK JP", "Yu Gothic"],
        ("ja", _) => &["Meiryo", "Yu Gothic", "Noto Sans CJK JP", "MS Gothic"],
        ("zh-Hans", _) => &["Microsoft YaHei", "DengXian", "SimSun"],
        ("zh-Hant", _) => &["Microsoft JhengHei", "MingLiU"],
        ("ko", _) => &["Malgun Gothic", "Gulim", "Batang"],
        (_, "serif") => &["Times New Roman", "Cambria", "Georgia", "Liberation Serif"],
        (_, "monospace") => &[
            "Consolas",
            "Courier New",
            "Cascadia Mono",
            "DejaVu Sans Mono",
        ],
        _ => &[
            "Arial",
            "Segoe UI",
            "Calibri",
            "Liberation Sans",
            "DejaVu Sans",
        ],
    };
    let mut faces: Vec<_> = db.faces().collect();
    faces.sort_by_cached_key(|f| {
        (
            preferred
                .iter()
                .position(|n| f.families.iter().any(|(s, _)| s == n))
                .unwrap_or(preferred.len()),
            (f.style != Style::Normal) != style.italic,
            f.weight.0.abs_diff(style.weight),
        )
    });
    faces.into_iter().map(|face| face.id).collect()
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
        FontMeasurer {
            set: self,
            faces,
            graphemes: GraphemeClusterSegmenter::new(),
        }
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
        let mut boundaries = self.graphemes.segment_str(s);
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

fn database() -> &'static Database {
    static DB: OnceLock<Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = Database::new();
        db.load_system_fonts();
        db
    })
}

pub(super) fn interpret_settings() -> hayro::hayro_interpret::InterpreterSettings {
    use hayro::hayro_interpret::{InterpreterSettings, font::FontQuery, hayro_cmap::CidFamily};
    static SETTINGS: OnceLock<InterpreterSettings> = OnceLock::new();
    SETTINGS
        .get_or_init(|| {
            let mut settings = InterpreterSettings::default();
            let builtin = settings.font_resolver.clone();
            settings.font_resolver = Arc::new(move |query| {
                let FontQuery::Fallback(q) = query else {
                    return builtin(query);
                };
                let db = database();
                let names = [
                    q.post_script_name.as_deref(),
                    q.font_name.as_deref(),
                    q.font_family.as_deref(),
                ];
                let matched = db.faces().find(|face| {
                    names.iter().flatten().any(|s| {
                        face.post_script_name.eq_ignore_ascii_case(s)
                            || face.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(s))
                    })
                });
                let region = q.character_collection.as_ref().map(|c| &c.family);
                let family = match region {
                    Some(CidFamily::AdobeJapan1) => {
                        if q.is_serif {
                            "Yu Mincho"
                        } else {
                            "Meiryo"
                        }
                    }
                    Some(CidFamily::AdobeGB1) => "Microsoft YaHei",
                    Some(CidFamily::AdobeCNS1) => "Microsoft JhengHei",
                    Some(CidFamily::AdobeKorea1) => "Malgun Gothic",
                    _ => {
                        return matched
                            .and_then(|f| font_bytes(f.id))
                            .map(|(bytes, index)| (bytes as _, index))
                            .or_else(|| builtin(query));
                    }
                };
                let id = matched.map(|f| f.id).or_else(|| {
                    db.query(&fontdb::Query {
                        families: &[fontdb::Family::Name(family)],
                        weight: fontdb::Weight(q.font_weight as u16),
                        style: if q.is_italic {
                            Style::Italic
                        } else {
                            Style::Normal
                        },
                        ..Default::default()
                    })
                });
                id.and_then(font_bytes)
                    .map(|(bytes, index)| (bytes as _, index))
                    .or_else(|| builtin(query))
            });
            settings
        })
        .clone()
}
