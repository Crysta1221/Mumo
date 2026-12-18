//! Active-recall prompts and validation of the returned quiz cards.

use reqwest::Client;
use serde_json::Value;

use super::markdown_formatting_rules;
use crate::{
    byok::PreparedTarget,
    harness::{
        json::run_json_task,
        prompt::{
            build_glossary_block, build_history_block, cefr_target, learn_level_label, xml_block,
        },
        types::{HarnessReplyOutput, LearnLevel, ModeExecConfig, RunTurnInput},
    },
};

const QUIZ_SCHEMA: &str = r#"{
  "kind": "choice" | "fill" | "reply",
  "topic": "string (short {language} label of what is practiced)",
  "prompt": "string (choice: the question in the target language with the blank written as ____; fill: a definition in {language} or situation)",
  "choices": ["string", "string", "string", "string"],
  "answer": 0,
  "answers": ["string"],
  "hint": "string (short {language} clue that does not state the answer)",
  "explain": "string ({language} explanation of the answer)",
  "markdown": "string (only for kind 'reply': the {language} reply in Markdown)"
}
Use `choices` and `answer` only for kind "choice", `answers` only for "fill", `markdown` only for "reply"; omit the fields a kind does not use."#;

/// A drill turn: one question as a card, or a Markdown reply when the turn is not a request for a question (the learner
/// answering in text, or asking for something one question cannot hold, such as writing a full sentence).
pub(in crate::harness) async fn execute_learn_drill(
    target: &PreparedTarget,
    client: &Client,
    cfg: &ModeExecConfig,
    input: &RunTurnInput,
) -> Result<HarnessReplyOutput, String> {
    let level = cfg.learn_level.unwrap_or(LearnLevel::Intermediate);
    let target_desc = format!("{} ({})", cfg.target_lang_eng, cfg.target_lang);
    let glossary_block = build_glossary_block(
        input.glossary_enabled,
        &input.glossary_entries,
        &[&input.text],
    );
    let history_block = build_history_block(&input.history);

    let mut system_parts = vec![
        format!(
            "You are a bilingual active-recall language coach for a learner studying {target_desc} (level: {} / {}). Write topic, hints, explanations, fill prompts and reply prose in {}.",
            learn_level_label(level),
            cefr_target(level), input.explanation_language.name()
        ),
        "Write exactly ONE practice question per turn, never a list. Output ONLY a single valid JSON object with no markdown fences and no surrounding prose.".to_string(),
        "kind \"choice\": a multiple-choice question with four options. Write `prompt` in the target language and mark the blank as ____ (four underscores). Put the options in `choices` without any letter or \"(A)\" label, since the UI adds the letters, and set `answer` to the 0-based index of the single correct option. Suit grammar, part of speech and word choice.".to_string(),
        "kind \"fill\": a recall question for one word or short phrase. Write `prompt` in the explanation language as a definition or a situation, and list every accepted spelling of the target-language answer in `answers`. Avoid word counts in the prompt and hint unless requested. Verify every clue against the complete answer, counting particles and prepositions as words. Use plain text for the prompt and hint.".to_string(),
        "`hint` is a short clue that narrows the answer down without stating it. `explain` is a gentle explanation of why the answer is right; for \"choice\", also say why the other options do not fit.".to_string(),
        "If the user names a topic or a test style, follow it; otherwise calibrate to the learner's level. Do not repeat a question already in <CONVERSATION_HISTORY>. When the user asks for a question, another question, or the next question, always output kind \"choice\" or \"fill\" even if previous questions appear in <CONVERSATION_HISTORY>.".to_string(),
        "Only when the user message answers a question from <CONVERSATION_HISTORY> in text without asking for a new question, or asks for something one question cannot hold (such as translating a whole sentence), use kind \"reply\": put a concise evaluation or instruction in `markdown`, and offer one follow-up.".to_string(),
        markdown_formatting_rules(false, &cfg.target_lang_code, input.explanation_language.code()),
    ];
    if !glossary_block.is_empty() {
        system_parts
            .push("Respect <GLOSSARY> terminology hints when writing questions.".to_string());
    }

    let mut user_parts = Vec::new();
    if !history_block.is_empty() {
        user_parts.push(history_block);
    }
    if !glossary_block.is_empty() {
        user_parts.push(glossary_block);
    }
    user_parts.push(xml_block("USER_MESSAGE", &input.text));

    run_json_task(
        target,
        client,
        &system_parts.join("\n\n"),
        &user_parts.join("\n\n"),
        Some(0.6),
        &input.explanation_language.schema(QUIZ_SCHEMA),
        parse_quiz,
    )
    .await
}

/// A choice may come back labeled "(A) ..." or "A. ..." although the schema forbids it; the UI draws the letters.
fn strip_choice_label(choice: &str) -> &str {
    let s = choice.trim();
    let mut chars = s.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some('('), Some(letter), Some(')')) if letter.is_ascii_alphabetic() => s[3..].trim_start(),
        (Some(letter), Some('.' | ')' | ':'), Some(' ')) if letter.is_ascii_uppercase() => {
            s[2..].trim_start()
        }
        _ => s,
    }
}

fn trimmed_strings(val: Option<&Value>) -> Vec<String> {
    val.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Reads the model's drill turn: a question whose answer is in range, or a Markdown reply.
fn parse_quiz(val: &Value) -> Result<HarnessReplyOutput, String> {
    let obj = val
        .as_object()
        .ok_or_else(|| "Root must be a JSON object.".to_string())?;
    let text_of = |key: &str| {
        obj.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let kind = text_of("kind").ok_or_else(|| "Missing string field \"kind\".".to_string())?;

    if kind == "reply" {
        let markdown = text_of("markdown")
            .ok_or_else(|| "Missing non-empty string field \"markdown\".".to_string())?;
        return Ok(HarnessReplyOutput::Answer {
            markdown,
            discussion_title: None,
        });
    }

    let prompt = text_of("prompt")
        .ok_or_else(|| "Missing non-empty string field \"prompt\".".to_string())?;
    let explain = text_of("explain")
        .ok_or_else(|| "Missing non-empty string field \"explain\".".to_string())?;
    let topic = text_of("topic");
    let hint = text_of("hint");

    match kind.as_str() {
        "choice" => {
            let choices: Vec<String> = trimmed_strings(obj.get("choices"))
                .iter()
                .map(|c| strip_choice_label(c).to_string())
                .collect();
            if !(2..=6).contains(&choices.len()) {
                return Err("\"choices\" must list 2 to 6 non-empty strings.".to_string());
            }
            let answer = obj
                .get("answer")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .filter(|&n| n < choices.len())
                .ok_or_else(|| {
                    "\"answer\" must be the 0-based index of one of the choices.".to_string()
                })?;
            Ok(HarnessReplyOutput::Quiz {
                kind,
                topic,
                prompt,
                choices,
                answer: Some(answer),
                answers: Vec::new(),
                hint,
                explain,
            })
        }
        "fill" => {
            let answers = trimmed_strings(obj.get("answers"));
            if answers.is_empty() {
                return Err("\"answers\" must list at least one non-empty string.".to_string());
            }
            Ok(HarnessReplyOutput::Quiz {
                kind,
                topic,
                prompt,
                choices: Vec::new(),
                answer: None,
                answers,
                hint,
                explain,
            })
        }
        _ => Err("\"kind\" must be \"choice\", \"fill\" or \"reply\".".to_string()),
    }
}

#[cfg(test)]
mod tests;
