use super::*;

fn term(source: &str, target: &str) -> GlossaryEntryInput {
    GlossaryEntryInput {
        source: source.into(),
        target: target.into(),
        note: None,
    }
}

#[test]
fn plamo_uses_japanese_form_and_places_context_after_the_settings() {
    assert_eq!(plamo_form("丁寧体", "ja"), Some("polite"));
    assert_eq!(plamo_form("常体", "ja"), Some("plain"));
    assert_eq!(plamo_form("常体", "en"), None);
    assert_eq!(plamo_form("技術文書", "ja"), None);
    let glossary = [
        term(" Typical Value ", "代表値"),
        term("bad\nform=plain", "example"),
    ];
    let hints = LocalTranslationHints {
        style: None,
        context: Some("Technical Data Sheet"),
        glossary: &glossary,
    };
    let system = hints
        .plamo_system_prompt(
            "typical value and bad\nform=plain",
            Some("ja"),
            None,
            Some("polite"),
        )
        .unwrap();
    assert_eq!(
        system,
        "[plamo-translate]\ntarget_lang=ja\nform=polite\nglossary=Typical Value => 代表値\n---\nTechnical Data Sheet"
    );
}

#[test]
fn plamo_glossary_caps_matches_after_format_validation() {
    let mut glossary = vec![term("unrelated", "not a match"); 12];
    glossary.extend((0..6).flat_map(|_| {
        [
            term("known", "invalid => value"),
            term("known", "invalid\nvalue"),
        ]
    }));
    glossary.extend((0..13).map(|index| term("known", &format!("matched-{index:02}"))));
    let hints = LocalTranslationHints::for_capture(None, &glossary);
    let prompt = build_local_profile_prompt(
        Some(Profile::Plamo),
        "Known text",
        "Japanese",
        Some("ja"),
        None,
        None,
        &hints,
    )
    .unwrap()
    .unwrap();
    assert_eq!(prompt.system.matches("\nglossary=").count(), 12);
    assert!(prompt.system.contains("known => matched-00"));
    assert!(prompt.system.contains("known => matched-11"));
    assert!(!prompt.system.contains("matched-12"));
    assert!(!prompt.system.contains("invalid"));
    assert!(!prompt.system.contains("unrelated"));
}

#[test]
fn instruction_models_get_separate_source_and_reference_fields() {
    let glossary = [term("Typical Value", "代表値")];
    let hints = LocalTranslationHints {
        style: Some("Use a concise technical style.".into()),
        context: Some("Technical Data Sheet"),
        glossary: &glossary,
    };
    for prompt in [
        hints.hunyuan_prompt("Japanese", "Typical Value"),
        hints.index_prompt("Japanese", "Typical Value"),
    ] {
        assert!(prompt.contains("<SOURCE_TEXT>\nTypical Value\n</SOURCE_TEXT>"));
        assert!(prompt.contains("<DOCUMENT_CONTEXT>\nTechnical Data Sheet\n</DOCUMENT_CONTEXT>"));
        assert!(prompt.contains("Typical Value → 代表値"));
        assert!(prompt.contains("Use a concise technical style."));
    }
    assert!(
        hints
            .index_prompt("Japanese", "Typical Value")
            .contains("1. 〖硬性要求〗")
    );
}
