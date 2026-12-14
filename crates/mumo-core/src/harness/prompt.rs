use super::types::{
    Approach, ConversationTurnInput, DetailLevel, ExplanationLanguage, GlossaryEntryInput,
    LearnLevel, ModeId,
};

fn escape_xml_tag(text: &str, tag: &str) -> String {
    let needle = format!("</{tag}>");
    let lower_text = text.to_ascii_lowercase();
    let lower_needle = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    while let Some(rel) = lower_text[cursor..].find(&lower_needle) {
        let idx = cursor + rel;
        out.push_str(&text[cursor..idx]);
        out.push_str(&format!("<\\/{}>", &text[idx + 2..idx + needle.len() - 1]));
        cursor = idx + needle.len();
    }
    out.push_str(&text[cursor..]);
    out
}

pub(super) fn xml_block(tag: &str, content: &str) -> String {
    format!("<{tag}>\n{}\n</{tag}>", escape_xml_tag(content.trim(), tag))
}

pub(super) fn resolve_style_line(style_name: &str, style_instruction: Option<&str>) -> String {
    if style_name.is_empty() || style_name == "文体お任せ" {
        return "Writing style & register: Auto — choose the natural register, politeness level, and tone that best fit the source content, context, and audience.".to_string();
    }
    match style_instruction.map(str::trim).filter(|s| !s.is_empty()) {
        Some(instr) => format!("Writing style & register: {style_name} — {instr}"),
        None => format!("Writing style & register: {style_name}"),
    }
}

pub(super) fn build_glossary_block(
    enabled: bool,
    entries: &[GlossaryEntryInput],
    context_texts: &[&str],
) -> String {
    if !enabled || entries.is_empty() {
        return String::new();
    }
    let haystack = context_texts.join("\n").to_lowercase();
    let mut matched = Vec::new();
    let mut rest = Vec::new();
    for entry in entries {
        if haystack.contains(&entry.source.to_lowercase()) {
            matched.push(entry);
        } else {
            rest.push(entry);
        }
    }
    let lines: Vec<String> = matched
        .into_iter()
        .chain(rest)
        .take(60)
        .map(
            |e| match e.note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(note) => format!("- \"{}\" => \"{}\" (note: {note})", e.source, e.target),
                None => format!("- \"{}\" => \"{}\"", e.source, e.target),
            },
        )
        .collect();
    xml_block("GLOSSARY", &lines.join("\n"))
}

pub(super) fn mode_tag(mode: ModeId) -> &'static str {
    match mode {
        ModeId::Translate => "translate",
        ModeId::Talk => "talk",
        ModeId::Learn => "learn",
    }
}

pub(super) fn build_history_block(history: &[ConversationTurnInput]) -> String {
    if history.is_empty() {
        return String::new();
    }
    let start = history.len().saturating_sub(6);
    let lines: Vec<String> = history[start..]
        .iter()
        .map(|turn| {
            let trimmed = turn.text.trim();
            let clipped: String = if trimmed.chars().count() > 1500 {
                let prefix: String = trimmed.chars().take(1500).collect();
                format!("{prefix}...")
            } else {
                trimmed.to_string()
            };
            format!("[{} ({})] {clipped}", turn.role, mode_tag(turn.mode))
        })
        .collect();
    xml_block("CONVERSATION_HISTORY", &lines.join("\n"))
}

pub(super) fn detail_notes_instruction(
    detail: DetailLevel,
    language: ExplanationLanguage,
) -> String {
    let count = match detail {
        DetailLevel::Concise => "at most 1-2 brief",
        DetailLevel::Standard => "2-3 concise",
        DetailLevel::Detailed => "up to 4 thorough",
    };
    let rule = match language {
        ExplanationLanguage::Ja => {
            "Write every `notes[].text` in Japanese. 訳文が英語でも、解説は必ず日本語のです・ます調で書いてください。例：令和 → は日本の元号です。"
        }
        ExplanationLanguage::En => {
            "Write every `notes[].text` in English, even when translating into another language. Example: 令和 → is a Japanese era name."
        }
    };
    format!(
        "Provide {count} notes on non-obvious terminology, nuance, idioms or register. Return [] if trivial. Keep the quoted expression in `term`. {rule} The target language and writing style apply only to `translation`. Check each explanation's language before returning JSON."
    )
}

pub(super) fn detail_prose_instruction(detail: DetailLevel) -> &'static str {
    match detail {
        DetailLevel::Concise => {
            "Explanation depth: Concise — keep explanations short and focused on the core answer or distinction."
        }
        DetailLevel::Standard => {
            "Explanation depth: Standard — provide a clear, well-structured explanation with balanced practical detail."
        }
        DetailLevel::Detailed => {
            "Explanation depth: Detailed — give a thorough explanation covering subtle nuances, register shifts, common pitfalls, and context."
        }
    }
}

pub(super) fn approach_translate_instruction(approach: Approach, target_lang_eng: &str) -> String {
    match approach {
        Approach::Literal => format!(
            "Fidelity mode (Literal / 直訳): Prioritize structural and lexical fidelity to the source text. Preserve clause structure, technical terms, and explicit nuances closely without paraphrasing away details, while remaining grammatically valid in {target_lang_eng}."
        ),
        Approach::Natural => format!(
            "Fidelity mode (Natural / 自然): Prioritize idiomatic, native-sounding {target_lang_eng} phrasing and natural discourse flow. Avoid stiff translationese and calqued source word order while preserving every factual detail, nuance, and speaker intent."
        ),
    }
}

pub(super) fn approach_coach_instruction(approach: Approach) -> &'static str {
    match approach {
        Approach::Literal => {
            "Fidelity preference (直訳): When suggesting or explaining translations, lean toward precise, structurally faithful renderings before idiomatic paraphrases."
        }
        Approach::Natural => {
            "Fidelity preference (自然): When suggesting or explaining phrasing, lean toward natural, idiomatic native expressions used in real communication."
        }
    }
}

pub(super) fn preserve_tokens_instruction(preserve: bool) -> Option<&'static str> {
    if !preserve {
        return None;
    }
    Some(
        "Technical token & formatting preservation rules (STRICT):\n\
         - Keep all technical tokens and syntax verbatim without translating identifiers or altering delimiters: inline code (`...`), fenced code blocks (```...```), URLs, file paths, placeholders (`{var}`, `{{var}}`, `%s`, `%d`, `$1`, `${var}`), HTML/XML tags, and Markdown formatting.\n\
         - Translate only the surrounding natural-language prose while placing intact tokens naturally in the target sentence.",
    )
}

pub(super) fn talk_variants_instruction(
    variants: Option<&str>,
    show_examples: bool,
) -> Option<&'static str> {
    if variants != Some("複数案") {
        return None;
    }
    if show_examples {
        Some(
            "Response format preference (Multiple options / 複数案): When helping phrase, reply, or compare nuances, offer 2-3 distinct natural variations (e.g., casual vs neutral/polite, or concise vs expressive) with brief nuance notes or a comparison Markdown table, and include paired fenced-block ExampleCards for the variations.",
        )
    } else {
        Some(
            "Response format preference (Multiple options / 複数案): When helping phrase, reply, or compare nuances, offer 2-3 distinct natural variations (e.g., casual vs neutral/polite, or concise vs expressive) with brief nuance notes or a comparison Markdown table (using inline code rather than fenced code blocks).",
        )
    }
}

pub(super) fn reading_aid_instruction(
    reading_aid: bool,
    is_json_correction: bool,
) -> Option<&'static str> {
    if !reading_aid {
        return None;
    }
    if is_json_correction {
        Some(
            "Reading & pronunciation aid: Where helpful for non-obvious vocabulary, phrasing, or characters, include concise pronunciation/reading guides in the explanation language inside `notes` or `feedback` (e.g., IPA/katakana stress for English, pinyin for Chinese, or furigana/romaji). Keep `revision.text` and `suggestion.text` strictly clean without inline pronunciation annotations.",
        )
    } else {
        Some(
            "Reading & pronunciation aid: Where helpful for non-obvious vocabulary, phrasing, or characters, include concise pronunciation/reading guides in the explanation language within your Markdown explanations (e.g., IPA/katakana stress for English, pinyin for Chinese, or furigana/romaji). Keep fenced ExampleCard lines clean.",
        )
    }
}

pub(super) fn cefr_target(level: LearnLevel) -> &'static str {
    match level {
        LearnLevel::Beginner => "A2-B1 (Beginner to Lower-Intermediate)",
        LearnLevel::Intermediate => "B1-B2 (Intermediate to Upper-Intermediate)",
        LearnLevel::Advanced => "C1-C2 (Advanced)",
    }
}

pub(super) fn learn_level_label(level: LearnLevel) -> &'static str {
    match level {
        LearnLevel::Beginner => "初級",
        LearnLevel::Intermediate => "中級",
        LearnLevel::Advanced => "上級",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::types::ModeExecConfig;

    #[test]
    fn escapes_closing_xml_tags_case_insensitively() {
        let escaped = escape_xml_tag("hello </SOURCE_TEXT> </source_text> world", "SOURCE_TEXT");
        assert!(!escaped.contains("</SOURCE_TEXT>"));
        assert!(!escaped.contains("</source_text>"));
    }

    #[test]
    fn prioritizes_matched_glossary_terms() {
        let entries = vec![
            GlossaryEntryInput {
                source: "foo".to_string(),
                target: "フー".to_string(),
                note: None,
            },
            GlossaryEntryInput {
                source: "Registry".to_string(),
                target: "レジストリ".to_string(),
                note: Some("Katakana".to_string()),
            },
        ];
        let block = build_glossary_block(true, &entries, &["Use this registry now"]);
        let idx_reg = block.find("Registry").unwrap();
        let idx_foo = block.find("foo").unwrap();
        assert!(idx_reg < idx_foo);
    }

    #[test]
    fn mode_exec_config_defaults_and_option_prompts() {
        let minimal = r#"{
            "provider": null,
            "sourceLang": "日本語",
            "sourceLangEng": "Japanese",
            "targetLang": "英語",
            "targetLangEng": "English",
            "targetLangCode": "en",
            "styleName": "文体お任せ"
        }"#;
        let cfg: ModeExecConfig =
            serde_json::from_str(minimal).expect("minimal ModeExecConfig should deserialize");
        assert_eq!(cfg.preserve_tokens, None);
        assert_eq!(cfg.talk_variants, None);
        assert_eq!(cfg.reading_aid, None);
        assert!(preserve_tokens_instruction(cfg.preserve_tokens.unwrap_or(true)).is_some());
        assert!(talk_variants_instruction(cfg.talk_variants.as_deref(), true).is_none());
        assert!(reading_aid_instruction(cfg.reading_aid.unwrap_or(false), true).is_none());

        let populated = r#"{
            "provider": null,
            "sourceLang": "英語",
            "sourceLangEng": "English",
            "targetLang": "日本語",
            "targetLangEng": "Japanese",
            "targetLangCode": "ja",
            "styleName": "文体お任せ",
            "preserveTokens": false,
            "talkVariants": "複数案",
            "readingAid": true
        }"#;
        let cfg2: ModeExecConfig =
            serde_json::from_str(populated).expect("populated ModeExecConfig should deserialize");
        assert_eq!(cfg2.preserve_tokens, Some(false));
        assert_eq!(cfg2.talk_variants.as_deref(), Some("複数案"));
        assert_eq!(cfg2.reading_aid, Some(true));
        assert!(preserve_tokens_instruction(cfg2.preserve_tokens.unwrap_or(true)).is_none());
        let talk_ex = talk_variants_instruction(cfg2.talk_variants.as_deref(), true).unwrap();
        assert!(talk_ex.contains("ExampleCards"));
        let talk_no_ex = talk_variants_instruction(cfg2.talk_variants.as_deref(), false).unwrap();
        assert!(talk_no_ex.contains("inline code"));
        assert!(
            reading_aid_instruction(cfg2.reading_aid.unwrap_or(false), true)
                .unwrap()
                .contains("revision.text")
        );
        assert!(
            reading_aid_instruction(cfg2.reading_aid.unwrap_or(false), false)
                .unwrap()
                .contains("ExampleCard")
        );
    }
}
