//! Shared state, IPC payloads, and bounded translation cache for Snapshot.

use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::byok::ProviderTarget;
use crate::harness::capture::{CaptureBlockRole, GlossaryEntryInput};

use super::patch::Patch;

pub(crate) const MAX_CACHE_ENTRIES: usize = 1024;

/// Model entry synced from the frontend for the Snapshot HUD model picker.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotModelOption {
    #[serde(rename = "ref")]
    pub ref_id: String,
    pub name: String,
    pub provider_id: String,
    pub provider_name: String,
    pub kind: String,
    pub translation_only: bool,
}

fn default_source_lang_name() -> String {
    "自動判定".to_string()
}

fn default_target_lang_name() -> String {
    "日本語".to_string()
}

/// Configuration payload pushed from the main window whenever Snapshot settings or models change.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotSyncConfig {
    pub enabled: bool,
    #[serde(default)]
    pub inpaint_enabled: bool,
    pub target: Option<ProviderTarget>,
    #[serde(default)]
    pub targets_by_ref: HashMap<String, ProviderTarget>,
    pub active_model_ref: Option<String>,
    pub available_models: Vec<SnapshotModelOption>,
    #[serde(default = "default_source_lang_name")]
    pub source_lang_name: String,
    pub source_lang: Option<String>,
    #[serde(default)]
    pub source_lang_code: Option<String>,
    #[serde(default = "default_target_lang_name")]
    pub target_lang_name: String,
    pub target_lang: String,
    #[serde(default)]
    pub target_lang_code: String,
    pub style_instruction: Option<String>,
    pub glossary: Vec<GlossaryEntryInput>,
    pub capture_hotkey: String,
    pub peek_hotkey: String,
}

/// State emitted to the `"capture-hud"` window and returned by `snapshot_hud_state`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotHudState {
    pub selecting: bool,
    pub has_region: bool,
    pub translating: bool,
    pub peeking: bool,
    pub has_translation: bool,
    pub translated_text: String,
    pub active_model_ref: Option<String>,
    pub available_models: Vec<SnapshotModelOption>,
    pub source_lang_name: String,
    pub target_lang_name: String,
    pub capture_hotkey: String,
    pub peek_hotkey: String,
    pub error: Option<SnapshotHudError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum SnapshotHudError {
    Message(String),
    IncompleteTranslation {
        #[serde(rename = "missingBlocks")]
        missing_blocks: usize,
    },
}

/// Screen-space rectangle in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Window anchor used by `SetWinEventHook` tracking when a region belongs to a single window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WindowAnchor {
    pub hwnd: isize,
    pub whole: bool,
    pub dx: i32,
    pub dy: i32,
    pub dpi: u32,
}

/// An opaque version of a model connection. Cache keys never retain headers or credentials.
#[derive(Clone)]
pub(super) struct VersionedTarget {
    pub(super) target: ProviderTarget,
    pub(super) generation: u64,
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub(super) struct TranslationCacheContext {
    target_generation: u64,
    source_lang: Option<String>,
    source_lang_code: Option<String>,
    target_lang: String,
    target_lang_code: String,
    style_instruction: Option<String>,
    glossary_hash: u64,
}

impl TranslationCacheContext {
    pub(super) fn new(
        target_generation: u64,
        source_lang: Option<&str>,
        source_lang_code: Option<&str>,
        target_lang: &str,
        target_lang_code: &str,
        style_instruction: Option<&str>,
        glossary: &[GlossaryEntryInput],
    ) -> Self {
        let mut hasher = DefaultHasher::new();
        for entry in glossary {
            entry.source.hash(&mut hasher);
            entry.target.hash(&mut hasher);
            entry.note.hash(&mut hasher);
        }
        Self {
            target_generation,
            source_lang: source_lang.map(str::to_owned),
            source_lang_code: source_lang_code.map(str::to_owned),
            target_lang: target_lang.to_owned(),
            target_lang_code: target_lang_code.to_owned(),
            style_instruction: style_instruction.map(str::to_owned),
            glossary_hash: hasher.finish(),
        }
    }

    pub(super) fn key(
        self: &Arc<Self>,
        source_text: &str,
        role: Option<CaptureBlockRole>,
        max_chars: Option<usize>,
    ) -> TranslationCacheKey {
        TranslationCacheKey {
            context: self.clone(),
            source_text: source_text.to_owned(),
            role,
            max_chars,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct TranslationCacheKey {
    context: Arc<TranslationCacheContext>,
    source_text: String,
    role: Option<CaptureBlockRole>,
    max_chars: Option<usize>,
}

/// Bounded first-in, first-out cache of translated blocks.
#[derive(Debug)]
pub(super) struct TranslationCache {
    limit: usize,
    order: VecDeque<TranslationCacheKey>,
    entries: HashMap<TranslationCacheKey, String>,
}

impl Default for TranslationCache {
    fn default() -> Self {
        Self::with_limit(MAX_CACHE_ENTRIES)
    }
}

impl TranslationCache {
    pub(crate) fn with_limit(limit: usize) -> Self {
        Self {
            limit: limit.max(1),
            order: VecDeque::new(),
            entries: HashMap::new(),
        }
    }

    pub(super) fn get(&self, key: &TranslationCacheKey) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    pub(super) fn insert(&mut self, key: TranslationCacheKey, value: String) {
        if let Some(existing) = self.entries.get_mut(&key) {
            *existing = value;
            return;
        }
        while self.entries.len() >= self.limit {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, value);
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

pub(crate) struct SnapshotStateInner {
    pub enabled: bool,
    pub inpaint_enabled: bool,
    pub(super) target: Option<VersionedTarget>,
    targets_by_ref: HashMap<String, VersionedTarget>,
    target_generation: u64,
    pub active_model_ref: Option<String>,
    pub available_models: Vec<SnapshotModelOption>,
    pub source_lang_name: String,
    pub source_lang: Option<String>,
    pub source_lang_code: Option<String>,
    pub target_lang_name: String,
    pub target_lang: String,
    pub target_lang_code: String,
    pub style_instruction: Option<String>,
    pub glossary: Vec<GlossaryEntryInput>,
    pub capture_hotkey: String,
    pub peek_hotkey: String,

    pub session_id: u64,
    pub selecting: bool,
    pub region: Option<Region>,
    pub anchor: Option<WindowAnchor>,
    pub(super) translations: Vec<Option<String>>,
    pub(super) pending_capture: Option<(Region, Arc<[Patch]>)>,
    pub recognized: Option<(Region, Arc<[Patch]>)>,
    pub peeking: bool,
    pub translating: bool,
    pub cancel_tx: Option<watch::Sender<bool>>,
    pub error: Option<SnapshotHudError>,
    pub hud_expanded: bool,
    pub(super) cache: TranslationCache,
}

impl Default for SnapshotStateInner {
    fn default() -> Self {
        Self {
            enabled: false,
            inpaint_enabled: false,
            target: None,
            targets_by_ref: HashMap::new(),
            target_generation: 0,
            active_model_ref: None,
            available_models: Vec::new(),
            source_lang_name: default_source_lang_name(),
            source_lang: None,
            source_lang_code: None,
            target_lang_name: default_target_lang_name(),
            target_lang: "日本語".to_string(),
            target_lang_code: "ja".to_string(),
            style_instruction: None,
            glossary: Vec::new(),
            capture_hotkey: "Ctrl+Alt+T".to_string(),
            peek_hotkey: "Ctrl+Alt+Space".to_string(),
            session_id: 0,
            selecting: false,
            region: None,
            anchor: None,
            translations: Vec::new(),
            pending_capture: None,
            recognized: None,
            peeking: false,
            translating: false,
            cancel_tx: None,
            error: None,
            hud_expanded: false,
            cache: TranslationCache::default(),
        }
    }
}

fn translation_text(entry: &Option<String>) -> Option<&str> {
    entry
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

impl SnapshotStateInner {
    pub(super) fn sync_targets(
        &mut self,
        target: Option<ProviderTarget>,
        active_model_ref: Option<String>,
        targets_by_ref: HashMap<String, ProviderTarget>,
    ) -> bool {
        let mut previous = std::mem::take(&mut self.targets_by_ref);
        self.targets_by_ref = targets_by_ref
            .into_iter()
            .map(|(reference, target)| {
                let target = previous
                    .remove(&reference)
                    .filter(|previous| previous.target == target)
                    .unwrap_or_else(|| self.version_target(target));
                (reference, target)
            })
            .collect();

        let selected = target.map(|target| {
            let preferred = active_model_ref
                .as_ref()
                .and_then(|reference| self.targets_by_ref.get(reference));
            if let Some(known) = preferred
                && known.target == target
            {
                return known.clone();
            }
            // A standalone target may not be in the picker.
            if self.active_model_ref == active_model_ref
                && let Some(old) = &self.target
                && old.target == target
            {
                return old.clone();
            }
            self.version_target(target)
        });
        let version = |t: &Option<VersionedTarget>| t.as_ref().map(|t| t.generation);
        let changed = version(&self.target) != version(&selected);
        self.target = selected;
        self.active_model_ref = active_model_ref;
        changed
    }

    pub(super) fn select_target(&mut self, model_ref: &str) -> Result<bool, String> {
        let target = self
            .targets_by_ref
            .get(model_ref)
            .ok_or("選択したモデルが見つかりません。")?;
        if self.active_model_ref.as_deref() == Some(model_ref)
            && self.target.as_ref().map(|target| target.generation) == Some(target.generation)
        {
            return Ok(false);
        }
        self.target = Some(target.clone());
        self.active_model_ref = Some(model_ref.to_owned());
        Ok(true)
    }

    fn version_target(&mut self, target: ProviderTarget) -> VersionedTarget {
        self.target_generation = self.target_generation.wrapping_add(1);
        VersionedTarget {
            target,
            generation: self.target_generation,
        }
    }

    pub(super) fn is_translation_current(
        &self,
        session_id: u64,
        cancel: &watch::Receiver<bool>,
    ) -> bool {
        self.session_id == session_id && !*cancel.borrow()
    }

    /// Backdrop upgrades and translations share the recognition order, not screen coordinates.
    #[cfg(any(windows, test))]
    pub(super) fn apply_backdrops(
        &mut self,
        upgraded: Vec<(usize, Arc<super::patch::Backdrop>)>,
    ) -> bool {
        let pending = self.pending_capture.is_some();
        let Some((_, recognized)) = self.pending_capture.as_mut().or(self.recognized.as_mut())
        else {
            return false;
        };
        let recognized = Arc::make_mut(recognized);
        let mut visible = false;
        for (index, backdrop) in upgraded {
            if let Some(patch) = recognized.get_mut(index) {
                patch.backdrop = Some(backdrop);
                visible |= !pending
                    && self
                        .translations
                        .get(index)
                        .and_then(translation_text)
                        .is_some();
            }
        }
        visible
    }

    pub(super) fn publish_translations(&mut self, translations: Vec<Option<String>>) {
        if let Some(capture) = self.pending_capture.take() {
            self.recognized = Some(capture);
        }
        self.translations = translations;
    }

    pub(super) fn overlay_patches(&self) -> Vec<Patch> {
        let Some((_, recognized)) = &self.recognized else {
            return Vec::new();
        };
        recognized
            .iter()
            .zip(&self.translations)
            .filter_map(|(patch, translation)| {
                let text = translation_text(translation)?;
                let mut patch = patch.clone();
                patch.text = text.to_owned();
                Some(patch)
            })
            .collect()
    }

    pub(super) fn has_translation(&self) -> bool {
        self.translations
            .iter()
            .any(|entry| translation_text(entry).is_some())
    }

    pub(super) fn missing_translations(&self) -> usize {
        self.translations
            .iter()
            .filter(|entry| translation_text(entry).is_none())
            .count()
    }

    pub(crate) fn cancel_translation(&mut self) {
        self.pending_capture = None;
        if let Some(tx) = self.cancel_tx.take() {
            let _ = tx.send(true);
        }
        self.translating = false;
    }

    pub(crate) fn translated_text(&self) -> String {
        self.translations
            .iter()
            .filter_map(translation_text)
            .map(super::patch::plain_translation)
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(crate) fn hud_state(&self) -> SnapshotHudState {
        let translated_text = self.translated_text();
        SnapshotHudState {
            selecting: self.selecting,
            has_region: self.region.is_some(),
            translating: self.translating,
            peeking: self.peeking,
            has_translation: !translated_text.is_empty(),
            translated_text,
            active_model_ref: self.active_model_ref.clone(),
            available_models: self.available_models.clone(),
            source_lang_name: self.source_lang_name.clone(),
            target_lang_name: self.target_lang_name.clone(),
            capture_hotkey: self.capture_hotkey.clone(),
            peek_hotkey: self.peek_hotkey.clone(),
            error: self.error.clone(),
        }
    }

    pub(crate) fn clear_session(&mut self) {
        self.session_id = self.session_id.wrapping_add(1);
        self.cancel_translation();
        self.selecting = false;
        self.region = None;
        self.anchor = None;
        self.translations.clear();
        self.recognized = None;
        self.peeking = false;
        self.error = None;
        self.hud_expanded = false;
    }
}

/// State shared by capture callbacks and translation tasks.
#[derive(Default)]
pub(crate) struct SnapshotState {
    inner: Mutex<SnapshotStateInner>,
}

impl SnapshotState {
    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, SnapshotStateInner> {
        self.inner.lock().expect("snapshot state lock")
    }
}

#[cfg(test)]
mod tests;
