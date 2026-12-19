use super::*;

#[test]
fn preserves_markdown_inside_raw_and_fenced_translation_json() {
    let translation = "## 単体テスト\n\n```rust\n#[cfg(test)]\nmod tests;\n```\n\n## 統合テスト";
    let expected = serde_json::json!({"translation": translation, "notes": []});
    for raw in [expected.to_string(), format!("```json\n{expected}\n```")] {
        assert_eq!(parse_repaired_value(&raw).unwrap(), expected);
    }
}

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

#[test]
fn preserves_nested_formats_and_the_final_marker() {
    for sample in [
        r#"{"key":"a } \\"}","nested":[1,2]}"#,
        "| ID | Label |\r\n|---|---|\r\n| 1 | `{{name}}` |",
        "~~~yaml\nname: '例'\n~~~\n\n```xml\n<tag/>\n```",
        "ID,Label\n1,\"quoted, value\"\n2,😀",
        "00:00:00,001 --> 00:00:01,200\n字幕",
        r#"<tag attr="{}">日本語</tag> \n %s ${name}"#,
    ] {
        let expected = serde_json::json!({"translation":format!("{sample}\nEND"),"notes":[]});
        let raw = format!("Here is the answer:\n```json\n{expected}\n```");
        assert_eq!(parse_repaired_value(&raw).unwrap(), expected);
    }
}
