//! Read the PaddleOCR dictionary used by the CTC model.

/// Extracts the `PostProcess.character_dict` YAML sequence from PaddleOCR's `inference.yml`
/// into a newline-delimited dictionary file.
pub(super) fn extract_character_dict(yml: &str) -> Result<String, String> {
    let mut in_dict = false;
    let mut dict_indent = 0usize;
    let mut entries = Vec::new();

    for raw_line in yml.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if !in_dict {
            if trimmed == "character_dict:" {
                in_dict = true;
                dict_indent = indent;
            }
            continue;
        }
        if indent < dict_indent {
            break;
        }
        let Some(after_dash) = trimmed.strip_prefix('-') else {
            // Reached a sibling key at the same indentation.
            if indent <= dict_indent {
                break;
            }
            continue;
        };
        // A list item is `- <scalar>`.
        let raw_item = after_dash.strip_prefix(' ').unwrap_or(after_dash).trim();
        let decoded = decode_yaml_scalar(raw_item)?;
        if !decoded.is_empty() {
            // Keep one entry per line so raw `\r`/`\n` tokens never split dict lines and shift CTC indices.
            entries.push(decoded.replace(['\r', '\n'], " "));
        }
    }

    if entries.is_empty() {
        return Err("inference.yml に character_dict が見つかりませんでした。".into());
    }
    let mut out = entries.join("\n");
    out.push('\n');
    Ok(out)
}

fn decode_yaml_hex(
    chars: &mut std::str::Chars<'_>,
    digits: usize,
    prefix: char,
) -> Result<char, String> {
    let hex: String = chars.by_ref().take(digits).collect();
    if hex.len() != digits {
        return Err(format!("無効なYAMLエスケープです: \\{prefix}{hex}"));
    }
    let code = u32::from_str_radix(&hex, 16)
        .map_err(|_| format!("無効なYAMLエスケープです: \\{prefix}{hex}"))?;
    char::from_u32(code).ok_or_else(|| format!("無効なUnicodeコードポイントです: {code}"))
}

fn decode_yaml_scalar(raw: &str) -> Result<String, String> {
    if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        let inner = &raw[1..raw.len() - 1];
        return Ok(inner.replace("''", "'"));
    }
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        let inner = &raw[1..raw.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('x') => out.push(decode_yaml_hex(&mut chars, 2, 'x')?),
                Some('u') => out.push(decode_yaml_hex(&mut chars, 4, 'u')?),
                Some('U') => out.push(decode_yaml_hex(&mut chars, 8, 'U')?),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        }
        return Ok(out);
    }
    Ok(raw.to_string())
}
