use reqwest::Client;
use serde_json::Value;

use crate::byok::PreparedTarget;

use super::guardrails;
use super::prompt::xml_block;

const PARSE_ERR_PREFIX: &str = "HARNESS_PARSE_ERROR:";

pub(super) fn parse_err(message: impl Into<String>) -> String {
    format!("{PARSE_ERR_PREFIX}{}", message.into())
}

pub(super) fn strip_think_blocks(raw: &str) -> String {
    let mut text = raw.to_string();
    loop {
        let lower = text.to_ascii_lowercase();
        let Some(start) = lower.find("<think>") else {
            break;
        };
        if let Some(end_rel) = lower[start..].find("</think>") {
            let end = start + end_rel + "</think>".len();
            text.replace_range(start..end, "");
        } else {
            text.truncate(start);
            break;
        }
    }
    let lower = text.to_ascii_lowercase();
    if let Some(close_idx) = lower.rfind("</think>") {
        text = text[close_idx + "</think>".len()..].to_string();
    }
    text.trim().to_string()
}

fn unwrap_code_fence(text: &str) -> String {
    let trimmed = text.trim();
    if let Some(first_fence) = trimmed.find("```") {
        let after_open = &trimmed[first_fence + 3..];
        let after_lang = after_open
            .find('\n')
            .map(|idx| &after_open[idx + 1..])
            .unwrap_or(after_open);
        if let Some(close_fence) = after_lang.find("```") {
            let inner = after_lang[..close_fence].trim();
            if inner.contains('{') {
                return inner.to_string();
            }
        }
    }
    trimmed.to_string()
}

pub(super) fn extract_json_candidate(raw: &str) -> String {
    let clean = strip_think_blocks(raw);
    let unwrapped = unwrap_code_fence(&clean);
    let Some(start) = unwrapped.find('{') else {
        return unwrapped;
    };

    let bytes = unwrapped.as_bytes();
    let mut in_string: Option<u8> = None;
    let mut escaped = false;
    let mut depth: usize = 0;

    for (idx, &b) in bytes.iter().enumerate().skip(start) {
        if let Some(q) = in_string {
            if escaped {
                escaped = false;
                continue;
            }
            if b == b'\\' {
                escaped = true;
                continue;
            }
            if b == q {
                in_string = None;
            }
            continue;
        }
        if b == b'"' || b == b'\'' {
            in_string = Some(b);
        } else if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return unwrapped[start..=idx].to_string();
            }
        }
    }

    unwrapped[start..].to_string()
}

fn next_non_ws(chars: &[char], from: usize) -> Option<char> {
    chars[from..].iter().copied().find(|c| !c.is_whitespace())
}

fn repair_json_text(candidate: &str) -> String {
    let chars: Vec<char> = candidate.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(candidate.len() + 16);
    let mut stack: Vec<char> = Vec::new();
    let mut i = 0;
    let mut quote: Option<char> = None;
    let mut last_struct = '\0';

    while i < len {
        let ch = chars[i];
        if let Some(q) = quote {
            if ch == '\\' {
                if i + 1 < len {
                    let next = chars[i + 1];
                    if matches!(next, '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' | 'u') {
                        out.push('\\');
                        out.push(next);
                    } else if next == '\'' {
                        out.push('\'');
                    } else {
                        out.push_str("\\\\");
                        out.push(next);
                    }
                    i += 2;
                    continue;
                }
                out.push_str("\\\\");
                i += 1;
                continue;
            }
            if (q == '"' && ch == '"')
                || (q == '\'' && ch == '\'')
                || (q == '\u{201C}' && ch == '\u{201D}')
            {
                out.push('"');
                quote = None;
                last_struct = '"';
                i += 1;
                continue;
            }
            match ch {
                '"' => out.push_str("\\\""),
                '\r' => {
                    if i + 1 < len && chars[i + 1] == '\n' {
                        i += 1;
                    }
                    out.push_str("\\n");
                }
                '\n' => out.push_str("\\n"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => {}
                c => out.push(c),
            }
            i += 1;
            continue;
        }

        if ch.is_whitespace() {
            out.push(ch);
            i += 1;
            continue;
        }

        // Line & block comments outside strings.
        if ch == '/' && i + 1 < len && chars[i + 1] == '/' {
            i += 2;
            while i < len && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if ch == '/' && i + 1 < len && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < len && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }

        if ch == '"' || ch == '\'' || matches!(ch, '\u{201C}' | '\u{201E}' | '\u{201F}') {
            quote = Some(if ch == '"' || ch == '\'' {
                ch
            } else {
                '\u{201C}'
            });
            out.push('"');
            i += 1;
            continue;
        }

        // Trailing comma before `}` or `]`.
        if ch == ',' && matches!(next_non_ws(&chars, i + 1), Some('}') | Some(']')) {
            i += 1;
            continue;
        }

        if ch == '{' || ch == '[' {
            stack.push(ch);
            out.push(ch);
            last_struct = ch;
            i += 1;
            continue;
        }

        if ch == '}' || ch == ']' {
            let expected = if ch == '}' { '{' } else { '[' };
            if stack.last().copied() == Some(expected) {
                stack.pop();
            }
            out.push(ch);
            last_struct = ch;
            i += 1;
            continue;
        }

        if ch == ':' || ch == ',' {
            out.push(ch);
            last_struct = ch;
            i += 1;
            continue;
        }

        // Unquoted identifier or Python keyword.
        if ch.is_ascii_alphabetic() || ch == '_' || ch == '$' {
            let start = i;
            i += 1;
            while i < len
                && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '_' | '$' | '-'))
            {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let next = next_non_ws(&chars, i);
            if next == Some(':') && matches!(last_struct, '{' | ',' | '\0') {
                out.push('"');
                out.push_str(&word);
                out.push('"');
                last_struct = '"';
                continue;
            }
            match word.as_str() {
                "True" => out.push_str("true"),
                "False" => out.push_str("false"),
                "None" | "undefined" => out.push_str("null"),
                _ => out.push_str(&word),
            }
            last_struct = 'v';
            continue;
        }

        out.push(ch);
        last_struct = ch;
        i += 1;
    }

    if quote.is_some() {
        out.push('"');
    }

    let trimmed = out.trim_end();
    let mut final_out = if let Some(stripped) = trimmed.strip_suffix(',') {
        stripped.to_string()
    } else {
        out
    };

    while let Some(open) = stack.pop() {
        final_out.push(if open == '{' { '}' } else { ']' });
    }
    final_out
}

pub(super) fn parse_repaired_value(raw: &str) -> Result<Value, String> {
    let candidate = extract_json_candidate(raw);
    if let Ok(val) = serde_json::from_str::<Value>(&candidate) {
        return Ok(val);
    }
    let repaired = repair_json_text(&candidate);
    serde_json::from_str::<Value>(&repaired).map_err(|e| format!("Invalid JSON: {e}"))
}

pub(super) async fn run_json_task<T, F>(
    target: &PreparedTarget,
    client: &Client,
    system_prompt: &str,
    user_prompt: &str,
    temperature: Option<f32>,
    schema_description: &str,
    validate: F,
) -> Result<T, String>
where
    F: Fn(&Value) -> Result<T, String>,
{
    let protected = guardrails::protected_prompt(system_prompt);
    let first =
        guardrails::complete(target, client, system_prompt, user_prompt, temperature).await?;

    let mut last_error = match parse_repaired_value(&first.text) {
        Ok(val) => {
            guardrails::check_json(&protected, &val)?;
            match validate(&val) {
                Ok(ok) => return Ok(ok),
                Err(err) => err,
            }
        }
        Err(err) => err,
    };

    let repair_system = "You are a strict JSON syntax repair utility. Fix syntax errors or missing fields so the output is a single valid raw JSON object matching the schema. Output ONLY raw JSON with no markdown fences and no commentary.";
    let repair_user = format!(
        "Target schema:\n{schema_description}\n\n{}\n\n{}",
        xml_block("VALIDATION_ERROR", &last_error),
        xml_block("DRAFT_RESPONSE", &first.text),
    );

    let second =
        guardrails::complete(target, client, repair_system, &repair_user, Some(0.0)).await?;

    match parse_repaired_value(&second.text) {
        Ok(val) => {
            guardrails::check_json(&protected, &val)?;
            guardrails::check_json(&guardrails::protected_prompt(repair_system), &val)?;
            match validate(&val) {
                Ok(ok) => Ok(ok),
                Err(err) => Err(parse_err(format!(
                    "AIの応答を構造化データとして読み取れませんでした（{err}）"
                ))),
            }
        }
        Err(err) => {
            last_error = err;
            Err(parse_err(format!(
                "AIの応答を構造化データとして読み取れませんでした（{last_error}）"
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_think_fences_comments_and_trailing_commas() {
        let raw = r#"<think>reasoning</think>
Here is the output:
```json
{
  // comment
  translation: "Hello, \"world\"",
  notes: [{ term: 'greeting', text: 'は挨拶です', },],
}
```"#;
        let parsed = parse_repaired_value(raw).expect("should repair JSON");
        assert_eq!(parsed["translation"], "Hello, \"world\"");
        assert_eq!(parsed["notes"][0]["term"], "greeting");
    }

    #[test]
    fn closes_truncated_json_safely() {
        let raw = r#"{"verdict":"ok","points":["one","two""#;
        let parsed = parse_repaired_value(raw).expect("should close truncated JSON");
        assert_eq!(parsed["verdict"], "ok");
        assert_eq!(parsed["points"][1], "two");
    }
}
