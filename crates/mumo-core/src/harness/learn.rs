use reqwest::Client;
use serde_json::Value;

use crate::byok::PreparedTarget;

use super::json::{parse_err, run_json_task};
use super::prompt::{
    approach_coach_instruction, build_glossary_block, build_history_block, cefr_target,
    detail_prose_instruction, learn_level_label, reading_aid_instruction, resolve_style_line,
    xml_block,
};
use super::stream::{Sink, StreamOutput, stream_text};
use super::translate::coerce_notes;
use super::types::{
    CorrectionAxisOutput, CorrectionFeedbackOutput, HarnessReplyOutput, LearnKind, LearnLevel,
    ModeExecConfig, RawCorrectionCardOutput, RunTurnInput,
};

const AXES_SPEC: [(&str, &str); 4] = [
    ("grammar", "文法・語法"),
    ("naturalness", "自然な表現"),
    ("tone", "トーン"),
    ("clarity", "伝わりやすさ"),
];

const CORRECTION_SCHEMA: &str = r#"{
  "cefrBand": "A1" | "A2" | "B1" | "B2" | "C1" | "C2",
  "levelLabel": "string ({language} level label)",
  "verdict": "string (1 concise {language} summary sentence)",
  "axes": [
    { "key": "grammar", "name": "文法・語法", "score": 1..4 },
    { "key": "naturalness", "name": "自然な表現", "score": 1..4 },
    { "key": "tone", "name": "トーン", "score": 1..4 },
    { "key": "clarity", "name": "伝わりやすさ", "score": 1..4 }
  ],
  "feedback": [
    { "mark": "good" | "warn" | "bad", "lead": "string (short {language} topic ending with ':')", "text": "string (concise {language} explanation)" }
  ],
  "revision": {
    "sub": "string (short {language} subtitle)",
    "text": "string (minimal-edit corrected text)",
    "notes": [{ "term": "string", "text": "string ({language} reason following the term)" }]
  },
  "suggestion": null | {
    "sub": "string (short {language} subtitle)",
    "text": "string (elevated native alternative)",
    "notes": [{ "term": "string", "text": "string ({language} reason following the term)" }]
  }
}"#;

pub(super) async fn execute_learn_correction(
    target: &PreparedTarget,
    client: &Client,
    cfg: &ModeExecConfig,
    input: &RunTurnInput,
    effective_text: &str,
) -> Result<HarnessReplyOutput, String> {
    let is_adjust = input.quote.as_ref().is_some_and(|q| q.intent == "adjust");
    let source_text = if is_adjust {
        input
            .quote
            .as_ref()
            .map(|q| q.text.trim())
            .unwrap_or(effective_text.trim())
    } else {
        effective_text.trim()
    }
    .to_string();

    let level = cfg.learn_level.unwrap_or(LearnLevel::Intermediate);
    let show_suggestion = cfg.show_suggestion.unwrap_or(true);
    let (system, user) = correction_prompts(
        input,
        cfg,
        effective_text,
        &source_text,
        is_adjust,
        level,
        show_suggestion,
    );

    run_json_task(
        target,
        client,
        &system,
        &user,
        Some(0.1),
        &input.explanation_language.schema(CORRECTION_SCHEMA),
        |val| parse_correction(val, &source_text, level, show_suggestion),
    )
    .await
}

/// The system and the user prompt of a correction: the rules, the learner's level and style, the glossary and the
/// history, and the text (or the quote and the instruction to adjust it).
fn correction_prompts(
    input: &RunTurnInput,
    cfg: &ModeExecConfig,
    effective_text: &str,
    source_text: &str,
    is_adjust: bool,
    level: LearnLevel,
    show_suggestion: bool,
) -> (String, String) {
    let target_desc = format!("{} ({})", cfg.target_lang_eng, cfg.target_lang);

    let glossary_block = build_glossary_block(
        input.glossary_enabled,
        &input.glossary_entries,
        &[source_text, &input.text],
    );
    let history_block = build_history_block(&input.history);

    let mut system_parts = vec![
        format!(
            "You are an expert language instructor and Grammatical Error Correction (GEC) assessor for a learner writing in {target_desc}. Write all explanations, feedback, labels and subtitles in {}. Keep corrected and suggested texts in the learner's language.",
            input.explanation_language.name()
        ),
        format!(
            "Target language hint: {target_desc}. If the learner text is clearly written in another language (e.g. routed from general chat), evaluate and correct it in that language accurately."
        ),
        format!(
            "Target proficiency: {} ({}).",
            learn_level_label(level),
            cefr_target(level)
        ),
        approach_coach_instruction(input.approach).to_string(),
        detail_prose_instruction(input.detail).to_string(),
    ];
    if let Some(rule) = reading_aid_instruction(cfg.reading_aid.unwrap_or(false), true) {
        system_parts.push(rule.to_string());
    }
    if !glossary_block.is_empty() {
        system_parts.push(
            "Respect <GLOSSARY> terminology hints when evaluating or revising domain vocabulary."
                .to_string(),
        );
    }
    system_parts.push(
        "Strict minimal-edit GEC rules for `revision.text`:\n\
         - Make the smallest possible grammatical, spelling, punctuation, and clear collocation/register fixes.\n\
         - Stay as close as possible to the learner's original phrasing and sentence structure; do NOT rephrase parts that are already grammatical.\n\
         - If the input has no errors, return the exact input verbatim in `revision.text` and say no correction is needed in `revision.sub`."
            .to_string(),
    );
    system_parts.push(if show_suggestion {
        "Optional native upgrade (`suggestion`): Set `suggestion` to null if `revision.text` is already natural and idiomatic for the target style and level. Otherwise provide one clearly elevated native alternative in `suggestion.text`.".to_string()
    } else {
        "Suggestion policy: Alternative suggestions are disabled. Always set \"suggestion\": null.".to_string()
    });
    system_parts.push(
        "Evaluation rubric & gentle coaching tone rules:\n\
         - Use a warm, supportive tone. Acknowledge what works well before suggesting adjustments and frame corrections constructively.\n\
         - Provide all 4 axes: grammar (文法・語法), naturalness (自然な表現), tone (トーン), clarity (伝わりやすさ), each scored 1..4 (4 = good, 3 = warn, 1 or 2 = bad). Evaluate grammar separately from clarity (do not penalize clarity for minor grammar slips).\n\
         - Provide 2-4 specific, encouraging `feedback` items citing exact phrases (include at least one positive `good` point whenever anything communicates well).\n\
         - Write `notes[].text` in the explanation language, continuing directly after `notes[].term`.\n\
         - NEVER include HTML diff tags (`<del>`, `<ins>`) anywhere in JSON fields; the client computes word-level diffs deterministically."
            .to_string(),
    );
    if input.explanation_language == super::types::ExplanationLanguage::Ja {
        system_parts.push("Use gentle, polite Japanese (です・ます調) and constructive suggestions such as 〜にすると、さらに自然になります。".into());
    }
    system_parts.push(if is_adjust {
        "The learner wants to adjust or re-evaluate <QUOTED_TEXT> based on <USER_INSTRUCTION>."
            .to_string()
    } else {
        "Evaluate the learner's text inside <LEARNER_TEXT>.".to_string()
    });
    system_parts.push(format!(
        "Output ONLY a single valid JSON object with no markdown fences and no surrounding prose:\n{}", input.explanation_language.schema(CORRECTION_SCHEMA)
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
    if is_adjust {
        user_parts.push(xml_block("QUOTED_TEXT", source_text));
        let instr = if effective_text.trim().is_empty() {
            "Re-evaluate and adjust the quoted text."
        } else {
            effective_text.trim()
        };
        user_parts.push(xml_block("USER_INSTRUCTION", instr));
    } else {
        user_parts.push(xml_block("LEARNER_TEXT", source_text));
    }

    (system_parts.join("\n\n"), user_parts.join("\n\n"))
}

/// Reads the model's correction into the reply: the level, the verdict, the four axes, the feedback, and the revision
/// with the optional suggestion as cards.
fn parse_correction(
    val: &Value,
    source_text: &str,
    level: LearnLevel,
    show_suggestion: bool,
) -> Result<HarnessReplyOutput, String> {
    let obj = val
        .as_object()
        .ok_or_else(|| "Root must be a JSON object.".to_string())?;
    let raw_cefr = obj
        .get("cefrBand")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_uppercase())
        .unwrap_or_default();
    let cefr_band = if matches!(raw_cefr.as_str(), "A1" | "A2" | "B1" | "B2" | "C1" | "C2") {
        Some(raw_cefr)
    } else {
        None
    };
    let level_label = obj
        .get("levelLabel")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            let prefix = cefr_band
                .as_deref()
                .map(|b| format!("{b} "))
                .unwrap_or_default();
            format!("{prefix}{}レベル", learn_level_label(level))
        });
    let verdict = obj
        .get("verdict")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing non-empty string field \"verdict\".".to_string())?
        .to_string();

    let raw_axes = obj.get("axes").and_then(Value::as_array);
    let axes: Vec<CorrectionAxisOutput> = AXES_SPEC
        .iter()
        .map(|&(key, name)| {
            let found = raw_axes.and_then(|arr| {
                arr.iter().find(|item| {
                    item.as_object().is_some_and(|m| {
                        m.get("key").and_then(Value::as_str) == Some(key)
                            || m.get("name").and_then(Value::as_str) == Some(name)
                    })
                })
            });
            let score = found
                .and_then(|item| item.get("score"))
                .and_then(Value::as_f64)
                .map(|n| n.round().clamp(1.0, 4.0) as u8)
                .unwrap_or(3);
            let mark = match score {
                4.. => "good",
                3 => "warn",
                _ => "bad",
            }
            .to_string();
            CorrectionAxisOutput {
                key: key.to_string(),
                name: name.to_string(),
                mark,
                score,
            }
        })
        .collect();

    let mut feedback = Vec::new();
    if let Some(items) = obj.get("feedback").and_then(Value::as_array) {
        for item in items {
            let Some(f) = item.as_object() else {
                continue;
            };
            let text = f
                .get("text")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if text.is_empty() {
                continue;
            }
            let lead = f
                .get("lead")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("ポイント:");
            let mark = match f.get("mark").and_then(Value::as_str) {
                Some("good" | "warn" | "bad") => f.get("mark").and_then(Value::as_str).unwrap(),
                _ => "warn",
            };
            feedback.push(CorrectionFeedbackOutput {
                mark: mark.to_string(),
                lead: lead.to_string(),
                text: text.to_string(),
            });
        }
    }

    let rev_obj = obj
        .get("revision")
        .and_then(Value::as_object)
        .ok_or_else(|| "Missing object field \"revision\".".to_string())?;
    let rev_text = rev_obj
        .get("text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing non-empty string field \"revision.text\".".to_string())?
        .to_string();
    let rev_sub = rev_obj
        .get("sub")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let rev_notes = coerce_notes(rev_obj.get("notes"));

    let mut cards = vec![RawCorrectionCardOutput {
        tab: "修正案".to_string(),
        sub: rev_sub,
        clean_text: rev_text.clone(),
        notes: rev_notes,
    }];

    if show_suggestion
        && let Some(sug_obj) = obj.get("suggestion").and_then(Value::as_object)
        && let Some(sug_text) = sug_obj
            .get("text")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != rev_text)
    {
        let sug_sub = sug_obj
            .get("sub")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        cards.push(RawCorrectionCardOutput {
            tab: "提案".to_string(),
            sub: sug_sub,
            clean_text: sug_text.to_string(),
            notes: coerce_notes(sug_obj.get("notes")),
        });
    }

    Ok(HarnessReplyOutput::Correction {
        source_text: source_text.to_string(),
        cefr_band,
        level_label,
        verdict,
        axes,
        feedback,
        cards,
    })
}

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
pub(super) async fn execute_learn_drill(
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
        "kind \"fill\": a recall question for one word or short phrase. Write `prompt` in the explanation language as a definition or a situation, and list every accepted spelling of the target-language answer in `answers`.".to_string(),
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
        return Ok(HarnessReplyOutput::Answer { markdown });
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
        "- Do NOT use fenced code blocks (```) anywhere; use inline code `` `term` `` for target-language words and phrases.".to_string()
    };
    format!(
        "Markdown formatting rules (strictly match the app's renderer):\n\
         {example_rule}\n\
         - Use GitHub-flavored Markdown tables when comparing nuances, registers, or situational choices.\n\
         - Use a GitHub alert for a short takeaway, emphasis, or caveat: write `> [!NOTE]` (note), `> [!TIP]` (tip), `> [!IMPORTANT]` (key point), `> [!WARNING]` (caution), or `> [!CAUTION]` (strong warning) on its own line, then the text on the following `>` lines. The UI draws the icon and the label, so write no emoji and no title of your own. Do not use `>` for anything else.\n\
         - Use `**bold**` sparingly for key takeaway phrases (rendered as plain bold) and inline code `` `term` `` for target-language words inside explanatory prose.\n\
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

    let (markdown, _) = stream_text(
        target,
        client,
        &system_parts.join("\n\n"),
        &user_parts.join("\n\n"),
        0.4,
        sink,
        StreamOutput::Markdown { attachment: None },
    )
    .await?;
    if markdown.is_empty() {
        return Err(parse_err("AIから空の応答が返されました。"));
    }
    Ok(HarnessReplyOutput::Answer { markdown })
}

#[cfg(test)]
mod quiz_tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn strips_letter_labels_from_choices() {
        assert_eq!(strip_choice_label("(A) thorough"), "thorough");
        assert_eq!(strip_choice_label("B. thoroughly"), "thoroughly");
        assert_eq!(strip_choice_label("C) efficient"), "efficient");
        assert_eq!(strip_choice_label("A fast reply"), "A fast reply");
        assert_eq!(strip_choice_label("  plain  "), "plain");
    }

    #[test]
    fn choice_needs_an_answer_inside_the_list() {
        let ok = json!({"kind":"choice","prompt":"He works ____.","choices":["(A) hard","B. hardly"],"answer":0,"explain":"副詞です。"});
        match parse_quiz(&ok).unwrap() {
            HarnessReplyOutput::Quiz {
                choices, answer, ..
            } => {
                assert_eq!(choices, ["hard", "hardly"]);
                assert_eq!(answer, Some(0));
            }
            _ => panic!("expected a quiz"),
        }
        let out_of_range =
            json!({"kind":"choice","prompt":"p","choices":["a","b"],"answer":2,"explain":"e"});
        assert!(parse_quiz(&out_of_range).is_err());
    }

    #[test]
    fn fill_needs_a_non_empty_answer_and_reply_becomes_markdown() {
        assert!(
            parse_quiz(&json!({"kind":"fill","prompt":"p","answers":["  "],"explain":"e"}))
                .is_err()
        );
        assert!(matches!(
            parse_quiz(&json!({"kind":"reply","markdown":"よくできました。"})).unwrap(),
            HarnessReplyOutput::Answer { .. }
        ));
    }
}
