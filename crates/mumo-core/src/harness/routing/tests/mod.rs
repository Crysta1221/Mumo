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
        quiz_discussion_title: false,
        next_quiz_format: None,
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
