//! Language learning turns and the Markdown contract shared with Chat mode.

mod correction;
mod drill;

use reqwest::Client;

use crate::byok::PreparedTarget;

use super::json::parse_err;
use super::prompt::{
    approach_coach_instruction, build_glossary_block, build_history_block, cefr_target,
    detail_prose_instruction, learn_level_label, reading_aid_instruction, resolve_style_line,
    xml_block,
};
use super::stream::{Sink, StreamOutput, stream_text};
use super::types::{HarnessReplyOutput, LearnKind, LearnLevel, ModeExecConfig, RunTurnInput};

pub(super) use correction::execute_learn_correction;
pub(super) use drill::execute_learn_drill;

pub(super) fn markdown_formatting_rules(
    show_examples: bool,
    target_code: &str,
    ui_code: &str,
) -> String {
    let example_rule = if show_examples {
        format!(
            "- Show every example sentence, including the learner's own sentence you are explaining, as one pair of consecutive fenced code blocks tagged with ISO language codes: the sentence in its own language (normally ```{target_code}), then its translation in ```{ui_code}. Place every opening and closing (```) fence on its own line—never on the same line as prose, sentence text, or another fence (never ``````{ui_code}). The UI turns each pair into one interactive ExampleCard with copy/audio buttons, so give each example its own pair and never put two examples in one. Never show an example sentence as a blockquote, as bold text, or inline with its translation in parentheses. Do NOT use fenced code blocks for anything other than paired language examples."
        )
    } else {
        "- Do NOT use fenced code blocks (```) anywhere; use inline code with exactly one backtick on each side, e.g. `term`, for target-language words and phrases.".to_string()
    };
    format!(
        "Markdown formatting rules (strictly match the app's renderer):\n\
         {example_rule}\n\
         - Use GitHub-flavored Markdown tables when comparing nuances, registers, or situational choices.\n\
         - Use a GitHub alert for a short takeaway, emphasis, or caveat: write `> [!NOTE]` (note), `> [!TIP]` (tip), `> [!IMPORTANT]` (key point), `> [!WARNING]` (caution), or `> [!CAUTION]` (strong warning) on its own line, then the text on the following `>` lines. The UI draws the icon and the label, so write no emoji and no title of your own. Do not use `>` for anything else.\n\
         - Use `**bold**` sparingly for key takeaway phrases (rendered as plain bold) and inline code with exactly one backtick on each side, e.g. `term`, for target-language words inside explanatory prose.\n\
         - Underline a phrase with `<u>…</u>` only when the user explicitly asks for underlining; never underline on your own."
    )
}

pub(super) async fn execute_learn_coach(
    target: &PreparedTarget,
    client: &Client,
    cfg: &ModeExecConfig,
    input: &RunTurnInput,
    kind: LearnKind,
    sink: &Sink,
) -> Result<HarnessReplyOutput, String> {
    let level = cfg.learn_level.unwrap_or(LearnLevel::Intermediate);
    let target_desc = format!("{} ({})", cfg.target_lang_eng, cfg.target_lang);
    let quoted_text = input.quote.as_ref().map(|q| q.text.as_str()).unwrap_or("");
    let glossary_block = build_glossary_block(
        input.glossary_enabled,
        &input.glossary_entries,
        &[&input.text, quoted_text],
    );
    let history_block = build_history_block(&input.history);

    let language = input.explanation_language.name();
    let role_line = match kind {
        LearnKind::Drill => format!(
            "You are a bilingual active-recall language coach running a focused drill in {target_desc} for a learner (level: {} / {}). Write instructions and explanations in {language}. If the learner is answering a previous drill prompt in <CONVERSATION_HISTORY>, evaluate their answer concisely in {language}, show a natural model phrasing, and offer 1 follow-up exercise. Otherwise, present 1-3 focused, practical exercises (such as translation or sentence transformation) calibrated to their level.",
            learn_level_label(level),
            cefr_target(level)
        ),
        _ => format!(
            "You are a bilingual language instructor explaining grammar, vocabulary, nuance, and usage in {target_desc} for a learner (level: {} / {}). Respond primarily in clear, natural {language}.",
            learn_level_label(level),
            cefr_target(level)
        ),
    };

    let mut system_parts = vec![
        role_line,
        approach_coach_instruction(input.approach).to_string(),
        detail_prose_instruction(input.detail).to_string(),
    ];
    if let Some(rule) = reading_aid_instruction(cfg.reading_aid.unwrap_or(false), false) {
        system_parts.push(rule.to_string());
    }
    if !glossary_block.is_empty() {
        system_parts.push(
            "Respect <GLOSSARY> terminology hints when giving examples or explanations."
                .to_string(),
        );
    }
    system_parts.push(markdown_formatting_rules(
        true,
        &cfg.target_lang_code,
        input.explanation_language.code(),
    ));

    let mut user_parts = vec![xml_block(
        "WRITING_STYLE",
        &resolve_style_line(&cfg.style_name, cfg.style_instruction.as_deref()),
    )];
    if !history_block.is_empty() {
        user_parts.push(history_block);
    }
    if !glossary_block.is_empty() {
        user_parts.push(glossary_block);
    }
    if !quoted_text.is_empty() {
        user_parts.push(xml_block("QUOTED_TEXT", quoted_text));
    }
    user_parts.push(xml_block("USER_MESSAGE", &input.text));

    let wants_title = input.quiz_discussion_title && kind == LearnKind::Explain;
    let output = if wants_title {
        system_parts.push(format!(
            "On the first line write TITLE: followed by a short, specific plain-text title in {language}. Name the topic of the user's question, using the quoted exercise to resolve references like ‘the other option’. Use at most 30 characters, no generic labels or Markdown. On the next line start the normal Markdown answer. The title is metadata, not part of the answer."
        ));
        StreamOutput::TitledMarkdown
    } else {
        StreamOutput::Markdown { attachment: None }
    };
    let (markdown, discussion_title) = stream_text(
        target,
        client,
        &system_parts.join("\n\n"),
        &user_parts.join("\n\n"),
        0.4,
        sink,
        output,
    )
    .await?;
    if markdown.is_empty() {
        return Err(parse_err("AIから空の応答が返されました。"));
    }
    Ok(HarnessReplyOutput::Answer {
        markdown,
        discussion_title,
    })
}
