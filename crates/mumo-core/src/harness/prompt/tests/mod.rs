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
