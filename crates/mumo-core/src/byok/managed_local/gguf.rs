use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;

use super::Profile;

const STRING: u32 = 8;
const ARRAY: u32 = 9;
const METADATA_LIMIT: u64 = 32 * 1024 * 1024;

pub(super) fn translation_profile(path: &Path) -> Option<Profile> {
    let mut metadata = BufReader::new(File::open(path).ok()?).take(METADATA_LIMIT);
    let template = chat_template(&mut metadata).ok()??;
    profile_for_template(&template)
}

fn profile_for_template(template: &str) -> Option<Profile> {
    let has_keys = |keys: &[&str]| keys.iter().all(|key| template.contains(key));
    if has_keys(&[
        "[plamo-translate]",
        "target_lang",
        "glossary",
        "context",
        "form",
    ]) {
        Some(Profile::Plamo)
    } else if has_keys(&["<start_of_turn>", "source_lang_code", "target_lang_code"]) {
        Some(Profile::TranslateGemma)
    } else {
        None
    }
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn read_bytes<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn u32_value(input: &mut impl Read) -> io::Result<u32> {
    Ok(u32::from_le_bytes(read_bytes(input)?))
}

fn u64_value(input: &mut impl Read) -> io::Result<u64> {
    Ok(u64::from_le_bytes(read_bytes(input)?))
}

fn string(input: &mut impl Read, limit: u64) -> io::Result<String> {
    let len = u64_value(input)?;
    if len > limit {
        return Err(invalid());
    }
    let mut bytes = vec![0; len as usize];
    input.read_exact(&mut bytes)?;
    String::from_utf8(bytes).map_err(|_| invalid())
}

fn skip(input: &mut impl Read, len: u64) -> io::Result<()> {
    if io::copy(&mut input.take(len), &mut io::sink())? != len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

fn scalar_width(kind: u32) -> Option<u64> {
    match kind {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

fn skip_strings(input: &mut impl Read, count: u64) -> io::Result<()> {
    for _ in 0..count {
        let len = u64_value(input)?;
        skip(input, len)?;
    }
    Ok(())
}

fn skip_value(input: &mut impl Read, kind: u32, depth: u8) -> io::Result<()> {
    match kind {
        STRING => skip_strings(input, 1),
        ARRAY if depth < 8 => {
            let element = u32_value(input)?;
            let count = u64_value(input)?;
            match element {
                STRING => skip_strings(input, count),
                ARRAY => {
                    for _ in 0..count {
                        skip_value(input, ARRAY, depth + 1)?;
                    }
                    Ok(())
                }
                _ => {
                    let width = scalar_width(element).ok_or_else(invalid)?;
                    skip(input, width.checked_mul(count).ok_or_else(invalid)?)
                }
            }
        }
        _ => skip(input, scalar_width(kind).ok_or_else(invalid)?),
    }
}

fn chat_template(input: &mut impl Read) -> io::Result<Option<String>> {
    if &read_bytes::<4>(input)? != b"GGUF" || !matches!(u32_value(input)?, 2 | 3) {
        return Err(invalid());
    }
    let _tensor_count = u64_value(input)?;
    let entry_count = u64_value(input)?;
    for _ in 0..entry_count {
        let key = string(input, 1 << 16)?;
        let kind = u32_value(input)?;
        if key == "tokenizer.chat_template" {
            if kind != STRING {
                return Err(invalid());
            }
            return string(input, 1 << 20).map(Some);
        }
        skip_value(input, kind, 0)?;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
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
}
