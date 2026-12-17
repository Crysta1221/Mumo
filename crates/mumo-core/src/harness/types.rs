use serde::{Deserialize, Serialize};

use crate::byok::{AttachmentInput, ProviderTarget};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExplanationLanguage {
    #[default]
    Ja,
    En,
}

impl ExplanationLanguage {
    pub fn from_locale(locale: &str) -> Self {
        match locale {
            "en" => Self::En,
            _ => Self::Ja,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Ja => "Japanese",
            Self::En => "English",
        }
    }

    pub(super) fn code(self) -> &'static str {
        match self {
            Self::Ja => "ja",
            Self::En => "en",
        }
    }

    pub(super) fn schema(self, template: &str) -> String {
        template.replace("{language}", self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeId {
    Translate,
    Talk,
    Learn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum Approach {
    #[serde(rename = "自然")]
    Natural,
    #[serde(rename = "直訳")]
    Literal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum DetailLevel {
    #[serde(rename = "簡潔")]
    Concise,
    #[serde(rename = "標準")]
    Standard,
    #[serde(rename = "詳しく")]
    Detailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum LearnKind {
    #[serde(rename = "添削")]
    Correction,
    #[serde(rename = "解説")]
    Explain,
    #[serde(rename = "特訓")]
    Drill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum LearnLevel {
    #[serde(rename = "初級")]
    Beginner,
    #[serde(rename = "中級")]
    Intermediate,
    #[serde(rename = "上級")]
    Advanced,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlossaryEntryInput {
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationTurnInput {
    pub role: String,
    pub mode: ModeId,
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuoteInput {
    pub text: String,
    pub intent: String,
    #[serde(default)]
    pub style: Option<String>,
    /// Instruction of `style`, looked up by the frontend: the settings only know the style the sheet shows now.
    #[serde(default)]
    pub style_instruction: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeExecConfig {
    pub provider: Option<ProviderTarget>,
    pub source_lang: String,
    pub source_lang_eng: String,
    pub target_lang: String,
    pub target_lang_eng: String,
    pub target_lang_code: String,
    pub style_name: String,
    #[serde(default)]
    pub style_instruction: Option<String>,
    #[serde(default)]
    pub preserve_tokens: Option<bool>,
    #[serde(default)]
    pub show_notes: bool,
    #[serde(default)]
    pub show_examples: Option<bool>,
    #[serde(default)]
    pub talk_variants: Option<String>,
    #[serde(default)]
    pub learn_kind: Option<LearnKind>,
    #[serde(default)]
    pub learn_level: Option<LearnLevel>,
    #[serde(default)]
    pub show_suggestion: Option<bool>,
    #[serde(default)]
    pub reading_aid: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeTargetsInput {
    pub translate: ModeExecConfig,
    pub talk: ModeExecConfig,
    pub learn: ModeExecConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunTurnInput {
    #[serde(default)]
    pub explanation_language: ExplanationLanguage,
    pub current_mode: ModeId,
    pub auto_mode: bool,
    pub approach: Approach,
    pub detail: DetailLevel,
    pub glossary_enabled: bool,
    pub glossary_entries: Vec<GlossaryEntryInput>,
    pub text: String,
    #[serde(default)]
    pub attachment: Option<AttachmentInput>,
    #[serde(default)]
    pub document_passage_retry: bool,
    #[serde(skip)]
    pub quiz_discussion_title: bool,
    #[serde(default)]
    pub document_context: Option<String>,
    #[serde(default)]
    pub change_language: Option<String>,
    #[serde(default)]
    pub change_language_eng: Option<String>,
    #[serde(default)]
    pub change_style_name: Option<String>,
    #[serde(default)]
    pub change_style_instruction: Option<String>,
    #[serde(default)]
    pub quote: Option<QuoteInput>,
    #[serde(default)]
    pub history: Vec<ConversationTurnInput>,
    pub mode_targets: ModeTargetsInput,
    /// Ordered list of known target languages from the frontend (`name`, `english`, `code`).
    pub known_languages: Vec<LanguageSpecInput>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageSpecInput {
    pub name: String,
    pub english: String,
    pub code: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyBackInput {
    #[serde(default)]
    pub explanation_language: ExplanationLanguage,
    pub provider: ProviderTarget,
    pub source_text: String,
    pub translation_text: String,
    pub source_lang: String,
    pub source_lang_eng: String,
    pub back_lang_code: Option<String>,
    pub translation_lang_code: Option<String>,
    #[serde(default)]
    pub detected_language: Option<String>,
    #[serde(default)]
    pub detected_language_eng: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslationNoteOutput {
    pub term: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckOutput {
    pub verdict: String,
    pub points: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionAxisOutput {
    pub key: String,
    pub name: String,
    pub mark: String,
    pub score: u8,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionFeedbackOutput {
    pub mark: String,
    pub lead: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RawCorrectionCardOutput {
    pub tab: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    pub clean_text: String,
    pub notes: Vec<TranslationNoteOutput>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum HarnessReplyOutput {
    Translation {
        text: String,
        #[serde(rename = "providerId")]
        provider_id: String,
        #[serde(rename = "modelId")]
        model_id: String,
        #[serde(rename = "translationOnly")]
        translation_only: bool,
        source: String,
        target: String,
        style: String,
        #[serde(rename = "detectedLanguage", skip_serializing_if = "Option::is_none")]
        detected_language: Option<String>,
        /// What was actually translated (after routing stripped any command prefix). Absent when adjusting a
        /// quoted translation: the frontend carries the original over.
        #[serde(rename = "sourceText", skip_serializing_if = "Option::is_none")]
        source_text: Option<String>,
        notes: Vec<TranslationNoteOutput>,
    },
    Answer {
        markdown: String,
        #[serde(rename = "discussionTitle", skip_serializing_if = "Option::is_none")]
        discussion_title: Option<String>,
    },
    Correction {
        #[serde(rename = "sourceText")]
        source_text: String,
        #[serde(rename = "cefrBand", skip_serializing_if = "Option::is_none")]
        cefr_band: Option<String>,
        #[serde(rename = "levelLabel")]
        level_label: String,
        verdict: String,
        axes: Vec<CorrectionAxisOutput>,
        feedback: Vec<CorrectionFeedbackOutput>,
        cards: Vec<RawCorrectionCardOutput>,
    },
    /// One practice question: `choice` carries `choices` and the index of the right one in `answer`, `fill` carries the
    /// accepted spellings in `answers`. The hint and the explanation come with it, so showing the hint needs no new call.
    #[serde(rename_all = "camelCase")]
    Quiz {
        kind: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        topic: Option<String>,
        prompt: String,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        choices: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        answer: Option<usize>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        answers: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        hint: Option<String>,
        explain: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunTurnOutput {
    pub resolved_mode: ModeId,
    pub model_ref: String,
    pub switch_ui_mode: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved_learn_kind: Option<LearnKind>,
    pub reply: HarnessReplyOutput,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyBackOutput {
    pub back: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<CheckOutput>,
}
