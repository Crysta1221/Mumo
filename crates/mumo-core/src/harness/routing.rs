use super::turn::config_for_mode;
use super::types::{LearnKind, ModeId, RunTurnInput};

fn has_japanese(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}')
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Translate,
    Correct,
}

const CORRECT_WORDS: [&str; 5] = ["添削", "校正", "文法チェック", "文法を確認", "直して"];

fn command_in(phrase: &str) -> Option<Command> {
    if CORRECT_WORDS.iter().any(|word| phrase.contains(word)) {
        return Some(Command::Correct);
    }
    if phrase.contains('訳') && (phrase.contains("して") || phrase.contains("お願い")) {
        return Some(Command::Translate);
    }
    None
}

/// Finds an explicit request wrapped around a passage: `<request>: <passage>` or `<passage>` followed by a short last
/// line that is the request. The passage is cut out of the input as it is, never retyped.
fn split_command(text: &str) -> Option<(Command, String)> {
    let text = text.trim();
    if let Some((idx, delimiter)) = text
        .char_indices()
        .find(|(_, c)| matches!(c, ':' | '：' | '\n'))
    {
        let head = text[..idx].trim();
        let body = text[idx + delimiter.len_utf8()..].trim();
        if head.chars().count() <= 40
            && body.chars().count() >= 2
            && let Some(command) = command_in(head)
        {
            return Some((command, body.to_string()));
        }
    }
    if let Some(idx) = text.rfind('\n') {
        let body = text[..idx].trim();
        let tail = text[idx + 1..].trim();
        if tail.chars().count() <= 20
            && body.chars().count() >= 2
            && let Some(command) = command_in(tail)
        {
            return Some((command, body.to_string()));
        }
    }
    None
}

/// Where a message goes, as decided by the rules or by the router model.
#[derive(Debug, Clone)]
pub(super) struct Routed {
    pub(super) mode: ModeId,
    pub(super) learn_kind: Option<LearnKind>,
    pub(super) extracted: Option<String>,
}

pub(super) enum Verdict {
    Decided(Routed),
    /// The rules cannot tell; the router model has to.
    Ask,
}

fn stay(mode: ModeId) -> Routed {
    Routed {
        mode,
        learn_kind: None,
        extracted: None,
    }
}

/// Settles what it can without a model, which is most turns: an explicit request, text with no Japanese in it while
/// translating, and Talk with auto-switch off (where a correction request is the only thing worth noticing).
pub(super) fn route_by_rules(current: ModeId, auto_mode: bool, text: &str) -> Verdict {
    let command = split_command(text);
    let correction = |body: String| Routed {
        mode: ModeId::Learn,
        learn_kind: Some(LearnKind::Correction),
        extracted: Some(body),
    };
    if !auto_mode {
        return Verdict::Decided(match command {
            Some((Command::Correct, body)) => correction(body),
            _ => stay(current),
        });
    }
    match command {
        Some((Command::Translate, body)) => {
            return Verdict::Decided(Routed {
                mode: ModeId::Translate,
                learn_kind: None,
                extracted: Some(body),
            });
        }
        Some((Command::Correct, body)) => return Verdict::Decided(correction(body)),
        None => {}
    }
    // While translating, text in another language is text to translate, whatever it says.
    if current == ModeId::Translate && !has_japanese(text) {
        return Verdict::Decided(stay(ModeId::Translate));
    }
    Verdict::Ask
}

/// What a turn will actually do once routing is settled.
pub(super) struct Plan {
    pub(super) mode: ModeId,
    pub(super) learn_kind: Option<LearnKind>,
    /// Talk with auto-switch off, asked for a correction: the correction runs, the screen stays in Talk.
    pub(super) inline_correction: bool,
    pub(super) text: String,
}

pub(super) fn plan_for(input: &RunTurnInput, routed: Option<&Routed>) -> Plan {
    let mut plan = Plan {
        mode: input.current_mode,
        learn_kind: None,
        inline_correction: false,
        text: input.text.clone(),
    };
    let Some(routed) = routed else {
        return plan;
    };
    if input.auto_mode {
        // Privacy guarantee: never auto-route a local translation turn onto a cloud provider.
        let current_is_local = config_for_mode(&input.mode_targets, input.current_mode)
            .provider
            .as_ref()
            .is_some_and(|p| {
                matches!(
                    p.kind,
                    crate::byok::types::ProviderKind::ManagedLocal
                        | crate::byok::types::ProviderKind::Ollama
                ) || crate::byok::http::is_local_url(&p.base_url)
            });
        let target_provider = config_for_mode(&input.mode_targets, routed.mode)
            .provider
            .as_ref();
        let target_is_local = target_provider.is_some_and(|p| {
            matches!(
                p.kind,
                crate::byok::types::ProviderKind::ManagedLocal
                    | crate::byok::types::ProviderKind::Ollama
            ) || crate::byok::http::is_local_url(&p.base_url)
        });
        if routed.mode != input.current_mode
            && (target_provider.is_none() || (current_is_local && !target_is_local))
        {
            return plan;
        }
        plan.mode = routed.mode;
        if routed.mode == ModeId::Learn {
            plan.learn_kind = routed.learn_kind.or(Some(current_learn_kind(input)));
        }
        if let Some(extracted) = &routed.extracted {
            plan.text = extracted.clone();
        }
    } else if input.current_mode == ModeId::Talk
        && routed.mode == ModeId::Learn
        && routed.learn_kind == Some(LearnKind::Correction)
    {
        // Keep Talk active visually when auto-switch is disabled while still fulfilling correction requests cleanly.
        plan.inline_correction = true;
        if let Some(extracted) = &routed.extracted {
            plan.text = extracted.clone();
        }
    }
    plan
}

pub(super) fn current_learn_kind(input: &RunTurnInput) -> LearnKind {
    input
        .mode_targets
        .learn
        .learn_kind
        .unwrap_or(LearnKind::Correction)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_requests_are_cut_out_verbatim() {
        let (command, body) =
            split_command("この英文を添削して：\nI looking forward to meet you.").unwrap();
        assert_eq!(command, Command::Correct);
        assert_eq!(body, "I looking forward to meet you.");

        let (command, body) = split_command("英語に訳して: 明日は休みです").unwrap();
        assert_eq!(command, Command::Translate);
        assert_eq!(body, "明日は休みです");

        let (command, body) = split_command("I looking forward to meet you.\n添削して").unwrap();
        assert_eq!(command, Command::Correct);
        assert_eq!(body, "I looking forward to meet you.");

        assert!(split_command("今日の天気は？").is_none());
        assert!(split_command("Note: 訳 not here").is_none());
    }

    #[test]
    fn rules_settle_most_turns_without_a_model() {
        // Translating text with no Japanese in it.
        assert!(matches!(
            route_by_rules(ModeId::Translate, true, "Where is the station?"),
            Verdict::Decided(r) if r.mode == ModeId::Translate
        ));
        // Japanese while translating may be the source or a question to the assistant: only a model can tell.
        assert!(matches!(
            route_by_rules(ModeId::Translate, true, "今の訳の意味は？"),
            Verdict::Ask
        ));
        // Talk with auto-switch off never asks a model.
        assert!(matches!(
            route_by_rules(ModeId::Talk, false, "どう違う？"),
            Verdict::Decided(r) if r.mode == ModeId::Talk
        ));
        let Verdict::Decided(r) = route_by_rules(ModeId::Talk, false, "添削して：I has a pen")
        else {
            panic!("a correction request is settled by the rules");
        };
        assert_eq!(r.mode, ModeId::Learn);
        assert_eq!(r.extracted.as_deref(), Some("I has a pen"));
        // A translation request in Talk with auto-switch off stays in Talk, as the router model did.
        let Verdict::Decided(r) = route_by_rules(ModeId::Talk, false, "英語に訳して：明日は休み")
        else {
            panic!("settled by the rules");
        };
        assert_eq!(r.mode, ModeId::Talk);
    }

    #[test]
    fn local_translation_mode_never_routes_to_cloud_when_target_mode_unconfigured() {
        use crate::byok::types::{AuthMode, ProviderKind, ProviderTarget};
        use crate::harness::types::{Approach, DetailLevel, ModeExecConfig, ModeTargetsInput};

        let local_target = ProviderTarget {
            provider_id: "mumo-local".into(),
            kind: ProviderKind::ManagedLocal,
            base_url: String::new(),
            model: "plamo-3-translate-0.8b".into(),
            auth_mode: AuthMode::None,
            auth_header_name: None,
            auth_header_prefix: None,
            custom_headers: Vec::new(),
            query_params: Vec::new(),
            translation_only: true,
        };
        let empty_cfg = ModeExecConfig {
            provider: None,
            source_lang: "自動判定".into(),
            source_lang_eng: "auto".into(),
            target_lang: "日本語".into(),
            target_lang_eng: "Japanese".into(),
            target_lang_code: "ja".into(),
            style_name: "文体お任せ".into(),
            style_instruction: None,
            preserve_tokens: Some(true),
            show_notes: false,
            show_examples: None,
            talk_variants: None,
            learn_kind: None,
            learn_level: None,
            show_suggestion: None,
            reading_aid: None,
        };
        let translate_cfg = ModeExecConfig {
            provider: Some(local_target),
            ..empty_cfg.clone()
        };
        let input = RunTurnInput {
            explanation_language: Default::default(),
            current_mode: ModeId::Translate,
            auto_mode: true,
            approach: Approach::Natural,
            detail: DetailLevel::Standard,
            glossary_enabled: false,
            glossary_entries: Vec::new(),
            text: "Hello world".into(),
            attachment: None,
            document_passage_retry: false,
            document_context: None,
            change_language: None,
            change_language_eng: None,
            change_style_name: None,
            change_style_instruction: None,
            quote: None,
            history: Vec::new(),
            mode_targets: ModeTargetsInput {
                translate: translate_cfg,
                talk: empty_cfg.clone(),
                learn: empty_cfg,
            },
            known_languages: Vec::new(),
        };

        // Even if a route suggests Talk/Learn, missing target provider keeps Translate (local).
        let routed_talk = Routed {
            mode: ModeId::Talk,
            learn_kind: None,
            extracted: None,
        };
        let plan = plan_for(&input, Some(&routed_talk));
        assert_eq!(plan.mode, ModeId::Translate);
        assert_eq!(plan.text, "Hello world");

        // Even when Talk has a cloud provider configured, a local Translate turn must NEVER
        // auto-route to a cloud provider without explicit user selection.
        let mut with_cloud_talk = input;
        with_cloud_talk.mode_targets.talk.provider = Some(ProviderTarget {
            provider_id: "openai".into(),
            kind: ProviderKind::Openai,
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4o-mini".into(),
            auth_mode: AuthMode::Bearer,
            auth_header_name: None,
            auth_header_prefix: None,
            custom_headers: Vec::new(),
            query_params: Vec::new(),
            translation_only: false,
        });
        let plan_with_cloud = plan_for(&with_cloud_talk, Some(&routed_talk));
        assert_eq!(plan_with_cloud.mode, ModeId::Translate);
        assert_eq!(plan_with_cloud.text, "Hello world");
    }
}
