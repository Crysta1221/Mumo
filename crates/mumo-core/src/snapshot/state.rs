//! Shared state, IPC payloads, and bounded translation cache for Snapshot.

use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::byok::ProviderTarget;
use crate::harness::capture::GlossaryEntryInput;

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

/// Language pair update dispatched from the HUD language selector.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotLanguageSelection {
    pub source_lang_name: String,
    pub source_lang: Option<String>,
    pub source_lang_code: Option<String>,
    pub target_lang_name: String,
    pub target_lang: String,
    pub target_lang_code: String,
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct TranslationCacheKey {
    pub model_key: String,
    pub source_lang: String,
    pub target_lang: String,
    pub style_instruction: String,
    pub glossary_hash: u64,
    pub source_text: String,
}

impl TranslationCacheKey {
    pub(crate) fn new(
        target: &ProviderTarget,
        source_lang: Option<&str>,
        target_lang: &str,
        style_instruction: Option<&str>,
        glossary: &[GlossaryEntryInput],
        source_text: &str,
    ) -> Self {
        let mut hasher = DefaultHasher::new();
        for entry in glossary {
            entry.source.hash(&mut hasher);
            entry.target.hash(&mut hasher);
            entry.note.hash(&mut hasher);
        }
        Self {
            model_key: format!(
                "{}:{}:{}",
                target.provider_id, target.model, target.translation_only
            ),
            source_lang: source_lang.unwrap_or("").trim().to_string(),
            target_lang: target_lang.trim().to_string(),
            style_instruction: style_instruction.unwrap_or("").trim().to_string(),
            glossary_hash: hasher.finish(),
            source_text: source_text.to_string(),
        }
    }
}

/// Bounded FIFO/LRU-style cache of translated blocks (capped at `MAX_CACHE_ENTRIES`).
#[derive(Debug)]
pub(crate) struct TranslationCache {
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

    pub(crate) fn get(&self, key: &TranslationCacheKey) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    pub(crate) fn insert(&mut self, key: TranslationCacheKey, value: String) {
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
    pub target: Option<ProviderTarget>,
    pub targets_by_ref: HashMap<String, ProviderTarget>,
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
    pub patches: Vec<Patch>,
    pub recognized: Option<(Region, Arc<[Patch]>)>,
    pub peeking: bool,
    pub translating: bool,
    pub cancel_tx: Option<watch::Sender<bool>>,
    pub error: Option<SnapshotHudError>,
    pub hud_expanded: bool,
    pub cache: TranslationCache,
}

impl Default for SnapshotStateInner {
    fn default() -> Self {
        Self {
            enabled: false,
            inpaint_enabled: false,
            target: None,
            targets_by_ref: HashMap::new(),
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
            patches: Vec::new(),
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

impl SnapshotStateInner {
    pub(crate) fn cancel_translation(&mut self) {
        if let Some(tx) = self.cancel_tx.take() {
            let _ = tx.send(true);
        }
        self.translating = false;
    }

    pub(crate) fn translated_text(&self) -> String {
        self.patches
            .iter()
            .map(|p| p.text.trim())
            .filter(|t| !t.is_empty())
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
            has_translation: !self.patches.is_empty() && !translated_text.is_empty(),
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
        self.patches.clear();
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
mod tests {
    use super::*;

    fn dummy_target(model: &str) -> ProviderTarget {
        serde_json::from_value(serde_json::json!({
            "providerId": "p1",
            "kind": "openai",
            "baseUrl": "https://api.openai.com/v1",
            "model": model,
            "authMode": "bearer",
            "translationOnly": false
        }))
        .unwrap()
    }

    #[test]
    fn translation_cache_evicts_oldest_above_limit() {
        let mut cache = TranslationCache::with_limit(MAX_CACHE_ENTRIES);
        let target = dummy_target("gpt-5-mini");
        for i in 0..(MAX_CACHE_ENTRIES + 10) {
            let key = TranslationCacheKey::new(
                &target,
                Some("en"),
                "ja",
                None,
                &[],
                &format!("line-{i}"),
            );
            cache.insert(key, format!("訳-{i}"));
        }
        assert_eq!(cache.len(), MAX_CACHE_ENTRIES);
        let evicted = TranslationCacheKey::new(&target, Some("en"), "ja", None, &[], "line-0");
        let kept = TranslationCacheKey::new(&target, Some("en"), "ja", None, &[], "line-10");
        assert!(cache.get(&evicted).is_none());
        assert_eq!(cache.get(&kept), Some("訳-10"));
    }

    #[test]
    fn ipc_structs_serialize_with_exact_camel_case_and_ref_key() {
        let model = SnapshotModelOption {
            ref_id: "p1:gpt-5-mini".into(),
            name: "GPT-5 Mini".into(),
            provider_id: "p1".into(),
            provider_name: "OpenAI".into(),
            kind: "openai".into(),
            translation_only: false,
        };
        let state = SnapshotHudState {
            selecting: false,
            has_region: true,
            translating: false,
            peeking: true,
            has_translation: true,
            translated_text: "こんにちは".into(),
            active_model_ref: Some("p1:gpt-5-mini".into()),
            available_models: vec![model],
            source_lang_name: "英語".into(),
            target_lang_name: "日本語".into(),
            capture_hotkey: "Ctrl+Alt+T".into(),
            peek_hotkey: "Ctrl+Alt+Space".into(),
            error: None,
        };
        let json = serde_json::to_value(&state).unwrap();
        assert_eq!(json["selecting"], false);
        assert_eq!(json["hasRegion"], true);
        assert_eq!(json["translating"], false);
        assert_eq!(json["peeking"], true);
        assert_eq!(json["hasTranslation"], true);
        assert_eq!(json["translatedText"], "こんにちは");
        assert_eq!(json["activeModelRef"], "p1:gpt-5-mini");
        assert_eq!(json["sourceLangName"], "英語");
        assert_eq!(json["targetLangName"], "日本語");
        assert_eq!(json["captureHotkey"], "Ctrl+Alt+T");
        assert_eq!(json["peekHotkey"], "Ctrl+Alt+Space");
        assert_eq!(json["availableModels"][0]["ref"], "p1:gpt-5-mini");
        assert_eq!(json["availableModels"][0]["providerId"], "p1");
        assert_eq!(json["availableModels"][0]["providerName"], "OpenAI");
        assert_eq!(json["availableModels"][0]["translationOnly"], false);
    }

    #[test]
    fn snapshot_sync_config_deserializes_targets_by_ref_and_lang_codes() {
        let payload = serde_json::json!({
            "enabled": true,
            "target": {
                "providerId": "p1",
                "kind": "openai",
                "baseUrl": "https://api.openai.com/v1",
                "model": "gpt-5-mini",
                "authMode": "bearer",
                "translationOnly": false
            },
            "targetsByRef": {
                "p1:gpt-5-mini": {
                    "providerId": "p1",
                    "kind": "openai",
                    "baseUrl": "https://api.openai.com/v1",
                    "model": "gpt-5-mini",
                    "authMode": "bearer",
                    "translationOnly": false
                }
            },
            "activeModelRef": "p1:gpt-5-mini",
            "availableModels": [],
            "sourceLangName": "英語",
            "sourceLang": "English",
            "sourceLangCode": "en",
            "targetLangName": "中国語（簡体字）",
            "targetLang": "Chinese Simplified",
            "targetLangCode": "zh-CN",
            "styleInstruction": null,
            "glossary": [],
            "captureHotkey": "Ctrl+Alt+T",
            "peekHotkey": "Ctrl+Alt+Space",
            "theme": {
                "mode": "system",
                "resolvedDark": false,
                "themeId": "space",
                "cssVars": {}
            }
        });
        let config: SnapshotSyncConfig = serde_json::from_value(payload).unwrap();
        assert_eq!(config.source_lang_name, "英語");
        assert_eq!(config.target_lang_name, "中国語（簡体字）");
        assert_eq!(config.source_lang_code.as_deref(), Some("en"));
        assert_eq!(config.target_lang_code, "zh-CN");
        assert!(config.targets_by_ref.contains_key("p1:gpt-5-mini"));
    }
}
