use super::*;

#[test]
fn plamo_uses_japanese_form_and_places_context_after_the_settings() {
    assert_eq!(plamo_form("丁寧体", "ja"), Some("polite"));
    assert_eq!(plamo_form("常体", "ja"), Some("plain"));
    assert_eq!(plamo_form("常体", "en"), None);
    assert_eq!(plamo_form("技術文書", "ja"), None);
    let hints = LocalTranslationHints {
        style: None,
        context: Some("Technical Data Sheet"),
        glossary: vec![("Typical Value", "代表値"), ("bad\nform=plain", "example")],
    };
    let mut system = "[plamo-translate]\ntarget_lang=ja".to_string();
    hints.append_plamo_options(&mut system, plamo_form("丁寧体", "ja"));
    assert_eq!(
        system,
        "[plamo-translate]\ntarget_lang=ja\nform=polite\nglossary=Typical Value => 代表値\n---\nTechnical Data Sheet"
    );
}

#[test]
fn instruction_models_get_separate_source_and_reference_fields() {
    let hints = LocalTranslationHints {
        style: Some("Use a concise technical style.".into()),
        context: Some("Technical Data Sheet"),
        glossary: vec![("Typical Value", "代表値")],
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
