//! System font catalog, face selection, and idle eviction of loaded font data.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock, RwLock},
    time::{Duration, Instant},
};

use fontdb::{Database, Style};

use super::{DocumentTypography, Font};

const FONT_CACHE_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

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
        guard.face_order.clear();
        guard.face_order.shrink_to_fit();
        guard.last_used = None;
        guard.sweep_scheduled = false;
        true
    } else {
        false
    }
}

pub(super) fn note_font_cache_activity() {
    let mut guard = global_cache().write().unwrap_or_else(|e| e.into_inner());
    if guard.bytes.is_empty() && guard.embeddable.is_empty() && guard.face_order.is_empty() {
        return;
    }
    guard.last_used = Some(Instant::now());
    if !guard.sweep_scheduled {
        guard.sweep_scheduled = true;
        drop(guard);
        let worker = std::thread::Builder::new()
            .name("pdf-font-cache-evict".into())
            .spawn(|| {
                loop {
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
                }
            });
        if worker.is_err() {
            global_cache()
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .sweep_scheduled = false;
        }
    }
}

pub(super) fn font_bytes(id: fontdb::ID) -> Option<(Arc<Vec<u8>>, u32)> {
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
    {
        let mut guard = global_cache().write().unwrap_or_else(|e| e.into_inner());
        if !matches!(guard.embeddable.get(&id), Some(Some(_))) {
            guard.bytes.entry(id).or_insert_with(|| loaded.clone());
        }
    }
    note_font_cache_activity();
    loaded
}

pub(super) fn ordered_faces(lang: &str, style: &DocumentTypography) -> Arc<Vec<fontdb::ID>> {
    let key = (lang.to_owned(), style.clone());
    if let Some(faces) = global_cache()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .face_order
        .get(&key)
    {
        return faces.clone();
    }
    let faces = Arc::new(sorted_faces(database(), lang, style));
    global_cache()
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .face_order
        .entry(key)
        .or_insert(faces)
        .clone()
}

fn covered_chars(data: &[u8], index: u32, missing: &HashSet<char>) -> Option<Vec<char>> {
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
            .collect(),
    )
}

// An unusable face can be skipped permanently. A face that merely lacks the
// current characters may still be needed by the next block.
fn scan_face(
    data: &[u8],
    index: u32,
    missing: &HashSet<char>,
    owned: impl FnOnce() -> Arc<Vec<u8>>,
) -> Result<Option<(Vec<char>, Font)>, ()> {
    let covered = covered_chars(data, index, missing).ok_or(())?;
    if covered.is_empty() {
        return Ok(None);
    }
    rustybuzz::Face::from_slice(data, index).ok_or(())?;
    let data = owned();
    let krilla = krilla::text::Font::new(data.clone().into(), index).ok_or(())?;
    Ok(Some((
        covered,
        Font {
            data,
            index,
            krilla,
        },
    )))
}

pub(super) fn select_face(id: fontdb::ID, missing: &HashSet<char>) -> Option<(Vec<char>, Font)> {
    let (cached, bytes) = {
        let guard = global_cache().read().unwrap_or_else(|e| e.into_inner());
        (
            guard.embeddable.get(&id).cloned(),
            guard.bytes.get(&id).cloned(),
        )
    };
    if let Some(font) = cached {
        let font = font?;
        let covered = covered_chars(&font.data, font.index, missing)?;
        return (!covered.is_empty()).then_some((covered, font));
    }
    let scanned = match bytes {
        Some(None) => Err(()),
        Some(Some((data, index))) => scan_face(&data, index, missing, || data.clone()),
        None => database()
            .with_face_data(id, |data, index| {
                scan_face(data, index, missing, || Arc::new(data.to_vec()))
            })
            .unwrap_or(Err(())),
    };
    match scanned {
        Ok(None) => None,
        Ok(Some((covered, font))) => {
            let mut guard = global_cache().write().unwrap_or_else(|e| e.into_inner());
            // The embeddable font owns the same bytes and serves raw lookups too.
            guard.bytes.remove(&id);
            guard.embeddable.insert(id, Some(font.clone()));
            Some((covered, font))
        }
        Err(()) => {
            global_cache()
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .embeddable
                .entry(id)
                .or_insert(None);
            None
        }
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

pub(super) fn database() -> &'static Database {
    static DB: OnceLock<Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = Database::new();
        db.load_system_fonts();
        db
    })
}
