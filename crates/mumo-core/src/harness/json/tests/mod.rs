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
