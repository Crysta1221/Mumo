use super::*;

fn push_string(bytes: &mut Vec<u8>, value: &str) {
    bytes.extend((value.len() as u64).to_le_bytes());
    bytes.extend(value.as_bytes());
}

#[test]
fn recognizes_an_installed_model_saved_before_template_detection() {
    let mut bytes = b"GGUF".to_vec();
    bytes.extend(3_u32.to_le_bytes());
    bytes.extend(0_u64.to_le_bytes());
    bytes.extend(2_u64.to_le_bytes());
    push_string(&mut bytes, "tokenizer.ggml.tokens");
    bytes.extend(ARRAY.to_le_bytes());
    bytes.extend(STRING.to_le_bytes());
    bytes.extend(1_u64.to_le_bytes());
    push_string(&mut bytes, "token");
    push_string(&mut bytes, "tokenizer.chat_template");
    bytes.extend(STRING.to_le_bytes());
    push_string(
        &mut bytes,
        "[plamo-translate] target_lang form glossary context",
    );
    let root = tempfile::tempdir().unwrap();
    let id = "a".repeat(64);
    let model = super::super::InstalledModel {
        id: id.clone(),
        repo: "unrelated/model".into(),
        file: "renamed.gguf".into(),
        size: bytes.len() as u64,
        profile: Profile::Chat,
    };
    let path = super::super::model_path(root.path(), &id);
    std::fs::write(
        path.with_extension("json"),
        serde_json::to_vec(&model).unwrap(),
    )
    .unwrap();
    std::fs::write(path, bytes).unwrap();
    let detected = super::super::read_model(root.path(), &id).unwrap();
    assert!(matches!(detected.profile, Profile::Plamo));
}

#[test]
fn distinguishes_translategemma_from_a_generic_gemma_template() {
    assert!(matches!(
        profile_for_template("<start_of_turn> source_lang_code target_lang_code"),
        Some(Profile::TranslateGemma)
    ));
    assert!(profile_for_template("<start_of_turn> user {{ message.content }}").is_none());
    assert!(profile_for_template("target_lang glossary context form").is_none());
}
