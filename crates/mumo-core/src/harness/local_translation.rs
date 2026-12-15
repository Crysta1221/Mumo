use crate::byok::managed_local::Profile;

use super::prompt::{resolve_style_line, xml_block};
use super::types::{GlossaryEntryInput, RunTurnInput};

pub(super) struct LocalProfilePrompt {
    pub(super) system: String,
    pub(super) user: String,
    pub(super) applied_style: Option<bool>,
}

#[derive(Default)]
pub(super) struct LocalTranslationHints<'a> {
    pub(super) style: Option<String>,
    context: Option<&'a str>,
    glossary: &'a [GlossaryEntryInput],
}

impl<'a> LocalTranslationHints<'a> {
    pub(super) fn new(
        input: &'a RunTurnInput,
        style_name: &str,
        style_instruction: Option<&str>,
        context: Option<&'a str>,
    ) -> Self {
        let glossary = if input.glossary_enabled {
            input.glossary_entries.as_slice()
        } else {
            &[]
        };
        let style = (!style_name.is_empty() && style_name != "文体お任せ")
            .then(|| resolve_style_line(style_name, style_instruction));
        Self {
            style,
            context,
            glossary,
        }
    }

    pub(super) fn for_capture(style: Option<&str>, glossary: &'a [GlossaryEntryInput]) -> Self {
        Self {
            style: style.map(str::to_owned),
            glossary,
            ..Self::default()
        }
    }

    pub(super) fn plamo_system_prompt(
        &self,
        source: &str,
        target_code: Option<&str>,
        source_code: Option<&str>,
        form: Option<&str>,
    ) -> Result<String, String> {
        let code = language_code(target_code).ok_or("翻訳先の言語コードを確認してください。")?;
        let mut system = format!(
            "[plamo-translate]\ntarget_lang={}",
            code.to_ascii_lowercase()
        );
        if let Some(src) = language_code(source_code) {
            system.push_str(&format!("\nsource_lang={}", src.to_ascii_lowercase()));
        }
        if let Some(form) = form {
            system.push_str("\nform=");
            system.push_str(form);
        }
        for (term, translation) in matched_glossary(self.glossary, source, |term, translation| {
            [term, translation]
                .iter()
                .all(|value| !value.contains(['\r', '\n']) && !value.contains("=>"))
        }) {
            system.push_str(&format!("\nglossary={term} => {translation}"));
        }
        if let Some(context) = self.context {
            system.push_str("\n---\n");
            system.push_str(context);
        }
        Ok(system)
    }

    pub(super) fn hunyuan_prompt(&self, target: &str, source: &str) -> String {
        let constraints = self.constraints(source, "Terminology: ", "");
        if constraints.is_empty() {
            return format!(
                "Translate the following text into {target}. Output only the translation:\n\n{source}"
            );
        }
        format!(
            "[Source Text]\n{}\n\n[Translation Tasks]\n{}\nTranslate only the source text into {target}. Output only the translation.",
            xml_block("SOURCE_TEXT", source),
            numbered(&constraints),
        )
    }

    pub(super) fn index_prompt(&self, target: &str, source: &str) -> String {
        let constraints = self.constraints(source, "〖硬性要求〗术语对照: ", "〖注意〗");
        if constraints.is_empty() {
            return format!(
                "请将以下文本翻译为{target}，直接输出翻译结果，不要进行任何解释。\n\n{source}"
            );
        }
        format!(
            "请将以下文本翻译成{target}，并且严格遵循所有约束要求。\n\n〖源文〗\n{}\n\n〖约束要求〗\n{}\n\n只输出译文，不要有任何额外说明。",
            xml_block("SOURCE_TEXT", source),
            numbered(&constraints),
        )
    }

    fn constraints(&self, source: &str, glossary_prefix: &str, note_prefix: &str) -> Vec<String> {
        let mut constraints = Vec::new();
        let glossary = matched_glossary(self.glossary, source, |_, _| true);
        if !glossary.is_empty() {
            let terms: Vec<_> = glossary
                .iter()
                .map(|(term, translation)| format!("{term} → {translation}"))
                .collect();
            constraints.push(format!("{glossary_prefix}{}", terms.join("、")));
        }
        if let Some(style) = &self.style {
            constraints.push(format!("{note_prefix}{style}"));
        }
        if let Some(context) = self.context {
            constraints.push(format!(
                "{note_prefix}Use the excerpts only to interpret terminology and the document type. Translate only the source text.\n{}",
                xml_block("DOCUMENT_CONTEXT", context),
            ));
        }
        constraints
    }
}

fn numbered(items: &[String]) -> String {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| format!("{}. {item}", index + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn plamo_form(style: &str, target_code: &str) -> Option<&'static str> {
    if !target_code.eq_ignore_ascii_case("ja") {
        return None;
    }
    match style {
        "常体" => Some("plain"),
        "丁寧体" => Some("polite"),
        _ => None,
    }
}

fn matched_glossary<'a>(
    entries: &'a [GlossaryEntryInput],
    source: &str,
    suitable: impl Fn(&str, &str) -> bool,
) -> Vec<(&'a str, &'a str)> {
    if entries.is_empty() {
        return Vec::new();
    }
    let lower = source.to_lowercase();
    entries
        .iter()
        .filter_map(|entry| {
            let term = entry.source.trim();
            let translation = entry.target.trim();
            (!term.is_empty()
                && !translation.is_empty()
                && term.len() + translation.len() <= 240
                && suitable(term, translation)
                && lower.contains(&term.to_lowercase()))
            .then_some((term, translation))
        })
        .take(12)
        .collect()
}

pub(super) fn language_code(code: Option<&str>) -> Option<&str> {
    code.filter(|code| {
        !code.is_empty()
            && code
                .bytes()
                .all(|byte| byte.is_ascii_alphabetic() || byte == b'-')
    })
}

pub(super) fn translate_gemma_prompt(target: &str, source: &str) -> String {
    format!(
        "Translate the following text into {target}. Reply with ONLY the translation.\n\nText:\n{source}"
    )
}

pub(super) fn build_local_profile_prompt(
    profile: Option<Profile>,
    source: &str,
    target_lang_eng: &str,
    target_code: Option<&str>,
    source_code: Option<&str>,
    form: Option<&str>,
    hints: &LocalTranslationHints<'_>,
) -> Result<Option<LocalProfilePrompt>, String> {
    match profile {
        Some(Profile::Plamo) => Ok(Some(LocalProfilePrompt {
            system: hints.plamo_system_prompt(source, target_code, source_code, form)?,
            user: source.to_owned(),
            applied_style: Some(form.is_some()),
        })),
        Some(Profile::Hunyuan) => Ok(Some(LocalProfilePrompt {
            system: String::new(),
            user: hints.hunyuan_prompt(target_lang_eng, source),
            applied_style: Some(hints.style.is_some()),
        })),
        Some(Profile::TranslateGemma) => Ok(Some(LocalProfilePrompt {
            system: String::new(),
            user: translate_gemma_prompt(target_lang_eng, source),
            applied_style: None,
        })),
        Some(Profile::Index) => Ok(Some(LocalProfilePrompt {
            system: String::new(),
            user: hints.index_prompt(target_lang_eng, source),
            applied_style: Some(hints.style.is_some()),
        })),
        Some(Profile::Chat) | None => Ok(None),
    }
}

#[cfg(test)]
mod tests;
