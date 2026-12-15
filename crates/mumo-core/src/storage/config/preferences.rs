//! Typed views over the extension fields in a legacy settings file.
//! Reading never rewrites the underlying JSON, including unknown or invalid values.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{
    harness::types::{Approach, DetailLevel, GlossaryEntryInput, LearnKind, LearnLevel},
    language::AUTO_SOURCE,
    style::AUTO_STYLE,
};

use super::{super::Mode, SettingsFile};

/// Persisted values, not labels for the active UI locale.
pub mod values {
    pub const NATURAL: &str = "自然";
    pub const LITERAL: &str = "直訳";
    pub const CONCISE: &str = "簡潔";
    pub const STANDARD: &str = "標準";
    pub const DETAILED: &str = "詳しく";
    pub const ENABLED: &str = "あり";
    pub const DISABLED: &str = "なし";
    pub const MULTIPLE: &str = "複数案";
    pub const CORRECTION: &str = "添削";
    pub const EXPLAIN: &str = "解説";
    pub const DRILL: &str = "特訓";
    pub const BEGINNER: &str = "初級";
    pub const INTERMEDIATE: &str = "中級";
    pub const ADVANCED: &str = "上級";
    pub const DEFAULT_JAPANESE_FORM: &str = "お任せ";
}
use values::*;

type Fields<'a> = Option<&'a Map<String, Value>>;

fn string<'a>(fields: Fields<'a>, key: &str, default: &'a str) -> &'a str {
    fields
        .and_then(|fields| fields.get(key))
        .and_then(Value::as_str)
        .unwrap_or(default)
}

fn default_target(mode: Mode) -> &'static str {
    match mode {
        Mode::Learn => "英語",
        Mode::Translate | Mode::Talk => "日本語",
    }
}

fn boolean(fields: Fields<'_>, key: &str, default: bool) -> bool {
    fields
        .and_then(|fields| fields.get(key))
        .and_then(Value::as_bool)
        .unwrap_or(default)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LanguagePair<'a> {
    pub source: &'a str,
    pub target: &'a str,
}

fn set_pair(fields: &mut Value, pair: LanguagePair<'_>) {
    if let Some(fields) = fields.as_object_mut() {
        fields.insert("source".into(), json!(pair.source));
        fields.insert("target".into(), json!(pair.target));
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommonSettings {
    pub approach: Approach,
    pub detail: DetailLevel,
    pub glossary: bool,
    pub auto_mode: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModeOption {
    Notes,
    PreserveTokens,
    AutoVerifyBack,
    Examples,
    Variants,
    LearnKind,
    LearnLevel,
    Suggestion,
    ReadingAid,
}

impl ModeOption {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Notes => "notes",
            Self::PreserveTokens => "preserveTokens",
            Self::AutoVerifyBack => "autoVerifyBack",
            Self::Examples => "examples",
            Self::Variants => "variants",
            Self::LearnKind => "kind",
            Self::LearnLevel => "level",
            Self::Suggestion => "suggestion",
            Self::ReadingAid => "readingAid",
        }
    }

    pub const fn choices(self) -> &'static [&'static str] {
        match self {
            Self::Notes | Self::PreserveTokens | Self::Examples | Self::Suggestion => {
                &[ENABLED, DISABLED]
            }
            Self::AutoVerifyBack | Self::ReadingAid => &[DISABLED, ENABLED],
            Self::Variants => &[STANDARD, MULTIPLE],
            Self::LearnKind => &[CORRECTION, EXPLAIN, DRILL],
            Self::LearnLevel => &[BEGINNER, INTERMEDIATE, ADVANCED],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ModeSettings<'a> {
    mode: Mode,
    fields: Fields<'a>,
}

impl<'a> ModeSettings<'a> {
    pub fn languages(self) -> LanguagePair<'a> {
        LanguagePair {
            source: string(self.fields, "source", AUTO_SOURCE),
            target: string(self.fields, "target", default_target(self.mode)),
        }
    }

    pub fn style(self) -> &'a str {
        string(self.fields, "style", AUTO_STYLE)
    }

    pub fn japanese_form(self) -> &'a str {
        string(self.fields, "japaneseForm", DEFAULT_JAPANESE_FORM)
    }

    pub fn glossary(self, common: bool) -> bool {
        boolean(self.fields, "glossary", common)
    }

    pub fn option(self, field: ModeOption) -> &'a str {
        string(self.fields, field.key(), field.choices()[0])
    }

    pub fn preserves_tokens(self) -> bool {
        self.option(ModeOption::PreserveTokens) != DISABLED
    }

    pub fn shows_notes(self) -> bool {
        self.option(ModeOption::Notes) != DISABLED
    }

    pub fn shows_examples(self) -> bool {
        self.option(ModeOption::Examples) != DISABLED
    }

    pub fn shows_suggestion(self) -> bool {
        self.option(ModeOption::Suggestion) != DISABLED
    }

    pub fn reading_aid(self) -> bool {
        self.option(ModeOption::ReadingAid) == ENABLED
    }

    pub fn talk_variants(self) -> &'a str {
        self.option(ModeOption::Variants)
    }

    pub fn learn_kind(self) -> LearnKind {
        match self.option(ModeOption::LearnKind) {
            EXPLAIN => LearnKind::Explain,
            DRILL => LearnKind::Drill,
            _ => LearnKind::Correction,
        }
    }

    pub fn learn_level(self) -> LearnLevel {
        match self.option(ModeOption::LearnLevel) {
            INTERMEDIATE => LearnLevel::Intermediate,
            ADVANCED => LearnLevel::Advanced,
            _ => LearnLevel::Beginner,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ModelRole {
    Translate,
    Talk,
    Learn,
    Snapshot,
}

impl From<Mode> for ModelRole {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Translate => Self::Translate,
            Mode::Talk => Self::Talk,
            Mode::Learn => Self::Learn,
        }
    }
}

impl ModelRole {
    pub const ALL: [Self; 4] = [Self::Translate, Self::Talk, Self::Learn, Self::Snapshot];

    pub const fn mode(self) -> Option<Mode> {
        match self {
            Self::Translate => Some(Mode::Translate),
            Self::Talk => Some(Mode::Talk),
            Self::Learn => Some(Mode::Learn),
            Self::Snapshot => None,
        }
    }

    pub const fn key(self) -> &'static str {
        match self.mode() {
            Some(mode) => mode.id(),
            None => "snapshot",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ModelSettings<'a> {
    roles: Fields<'a>,
    shared: Option<&'a Value>,
}

impl<'a> ModelSettings<'a> {
    pub fn pin(self, role: ModelRole) -> Option<&'a str> {
        self.roles?.get(role.key())?.as_str()
    }

    pub fn shared(self) -> Option<&'a str> {
        self.shared?.as_str()
    }

    pub fn has_shared_setting(self) -> bool {
        self.shared.is_some()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnapshotSettings<'a> {
    pub enabled: bool,
    pub inpaint_enabled: bool,
    pub capture_hotkey: &'a str,
    pub peek_hotkey: &'a str,
}

impl SettingsFile {
    fn fields(&self, group: &str) -> Fields<'_> {
        self.extra.get(group).and_then(Value::as_object)
    }

    pub fn common_settings(&self) -> CommonSettings {
        let fields = self.fields("common");
        CommonSettings {
            approach: match string(fields, "approach", NATURAL) {
                LITERAL => Approach::Literal,
                _ => Approach::Natural,
            },
            detail: match string(fields, "detail", STANDARD) {
                CONCISE => DetailLevel::Concise,
                DETAILED => DetailLevel::Detailed,
                _ => DetailLevel::Standard,
            },
            glossary: boolean(fields, "glossary", true),
            auto_mode: boolean(fields, "autoMode", true),
        }
    }

    fn write_common(&mut self, key: &str, value: Value) {
        let fields = self
            .extra
            .entry("common".into())
            .or_insert_with(|| json!({}));
        if !fields.is_object() {
            *fields = json!({});
        }
        fields[key] = value;
    }

    pub fn set_approach(&mut self, value: Approach) {
        self.write_common(
            "approach",
            json!(match value {
                Approach::Natural => NATURAL,
                Approach::Literal => LITERAL,
            }),
        );
    }

    pub fn set_detail(&mut self, value: DetailLevel) {
        self.write_common(
            "detail",
            json!(match value {
                DetailLevel::Concise => CONCISE,
                DetailLevel::Standard => STANDARD,
                DetailLevel::Detailed => DETAILED,
            }),
        );
    }

    pub fn set_glossary_enabled(&mut self, value: bool) {
        self.write_common("glossary", Value::Bool(value));
    }

    pub fn set_auto_mode(&mut self, value: bool) {
        self.write_common("autoMode", Value::Bool(value));
    }

    pub fn glossary_entries(&self) -> Vec<GlossaryEntryInput> {
        self.extra
            .get("glossary")
            .and_then(|value| Vec::deserialize(value).ok())
            .unwrap_or_default()
    }

    pub fn mode_settings(&self, mode: Mode) -> ModeSettings<'_> {
        ModeSettings {
            mode,
            fields: self.fields(mode.id()),
        }
    }

    fn mode_for_edit(&mut self, mode: Mode) -> &mut Value {
        let modes = self.extra.entry(mode.id().into()).or_insert(Value::Null);
        if !modes.is_object() {
            let target = default_target(mode);
            *modes = json!({"source": AUTO_SOURCE, "target": target, "style": AUTO_STYLE});
        }
        modes
    }

    pub fn set_languages(&mut self, mode: Mode, pair: LanguagePair<'_>) {
        set_pair(self.mode_for_edit(mode), pair);
    }

    pub fn set_snapshot_languages(&mut self, pair: LanguagePair<'_>) {
        // Existing Snapshot saves don't initialize unrelated translation options.
        let fields = self
            .extra
            .entry(Mode::Translate.id().into())
            .or_insert_with(|| json!({}));
        set_pair(fields, pair);
    }

    pub fn set_style(&mut self, mode: Mode, style: &str) {
        self.mode_for_edit(mode)["style"] = json!(style);
    }

    pub fn set_japanese_form(&mut self, mode: Mode, form: &str) {
        self.mode_for_edit(mode)["japaneseForm"] = json!(form);
    }

    pub fn set_mode_option(&mut self, mode: Mode, option: ModeOption, value: &str) {
        if option.choices().contains(&value) {
            self.mode_for_edit(mode)[option.key()] = json!(value);
        }
    }

    pub fn model_settings(&self) -> ModelSettings<'_> {
        ModelSettings {
            roles: self.fields("roleModels"),
            shared: self.extra.get("model"),
        }
    }

    pub fn set_shared_model(&mut self, reference: &str) {
        self.extra.insert("model".into(), json!(reference));
    }

    pub fn set_role_pin(&mut self, role: ModelRole, reference: Option<String>) {
        let roles = self
            .extra
            .entry("roleModels".into())
            .or_insert_with(|| json!({}));
        if let Some(roles) = roles.as_object_mut() {
            match reference {
                Some(reference) => {
                    roles.insert(role.key().into(), Value::String(reference));
                }
                None => {
                    roles.remove(role.key());
                }
            }
        }
    }

    pub fn snapshot_settings(&self) -> SnapshotSettings<'_> {
        let flag = |key| {
            self.extra
                .get(key)
                .and_then(Value::as_bool)
                .unwrap_or(false)
        };
        let hotkey = |key, default| {
            self.extra
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or(default)
        };
        SnapshotSettings {
            enabled: flag("snapshotEnabled"),
            inpaint_enabled: flag("snapshotInpaintEnabled"),
            capture_hotkey: hotkey("snapshotCaptureHotkey", "Ctrl+Alt+T"),
            peek_hotkey: hotkey("snapshotPeekHotkey", "Ctrl+Alt+Space"),
        }
    }

    pub fn auto_copy(&self) -> bool {
        self.extra
            .get("autoCopy")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub fn set_auto_copy(&mut self, value: bool) {
        self.extra.insert("autoCopy".into(), Value::Bool(value));
    }
}
