//! Proofreading prompts and normalization of model-generated correction cards.

use reqwest::Client;
use serde_json::Value;

use crate::{
    byok::PreparedTarget,
    harness::{
        json::run_json_task,
        prompt::{
            approach_coach_instruction, build_glossary_block, build_history_block, cefr_target,
            detail_prose_instruction, learn_level_label, reading_aid_instruction,
            resolve_style_line, xml_block,
        },
        translate::coerce_notes,
        types::{
            CorrectionAxisOutput, CorrectionFeedbackOutput, ExplanationLanguage,
            HarnessReplyOutput, LearnLevel, ModeExecConfig, RawCorrectionCardOutput, RunTurnInput,
        },
    },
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

pub(in crate::harness) async fn execute_learn_correction(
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
    if input.explanation_language == ExplanationLanguage::Ja {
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
