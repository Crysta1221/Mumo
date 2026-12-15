use super::super::guardrails;
use super::*;

fn block(id: usize, text: &str) -> CaptureBlockInput {
    CaptureBlockInput {
        id,
        text: text.to_string(),
        role: None,
        max_chars: None,
    }
}

#[test]
fn user_prompt_includes_role_and_max_chars_only_when_present() {
    let blocks = vec![
        CaptureBlockInput {
            id: 0,
            text: "Save".into(),
            role: Some(CaptureBlockRole::Label),
            max_chars: Some(8),
        },
        block(1, "Body paragraph"),
    ];
    let prompt = build_capture_user_prompt(&blocks, &blocks, 0..2, None, &[]);
    assert!(prompt.contains(r#""role":"label""#));
    assert!(prompt.contains(r#""maxChars":8"#));
    assert!(!prompt.contains(r#""id":1,"maxChars""#));
}

#[test]
fn parses_repaired_json_and_preserves_expected_order() {
    let raw = r#"<think>checking</think>
```json
{
  "translations": [
    { "id": 2, "text": "キャンセル" },
    { "id": 0, "text": "ファイル" },
    { "id": 1, "text": "保存", }
  ]
}
```"#;
    let parsed = parse_capture_response(raw, &[0, 1, 2]).expect("should parse capture JSON");
    assert_eq!(
        parsed,
        vec![
            CaptureBlockOutput {
                id: 0,
                text: "ファイル".into()
            },
            CaptureBlockOutput {
                id: 1,
                text: "保存".into()
            },
            CaptureBlockOutput {
                id: 2,
                text: "キャンセル".into()
            },
        ]
    );
}

#[test]
fn keeps_valid_translations_when_some_blocks_are_missing() {
    let raw = r#"{"translations":[{"id":0,"text":"OK"},{"id":5,"text":"Unexpected"}]}"#;
    let parsed = parse_capture_response(raw, &[0, 1]).unwrap();
    assert_eq!(
        parsed,
        vec![CaptureBlockOutput {
            id: 0,
            text: "OK".into()
        }]
    );
}

#[test]
fn chunks_at_block_limit_of_twenty() {
    let blocks: Vec<_> = (0..25).map(|i| block(i, &format!("Item {i}"))).collect();
    let chunks = chunk_blocks(&blocks);
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].len(), 20);
    assert_eq!(chunks[1].len(), 5);
}

#[test]
fn chunks_respect_char_budget_while_keeping_trailing_short_label() {
    let long_a = "a".repeat(800);
    let long_b = "b".repeat(650);
    let blocks = vec![block(0, &long_a), block(1, &long_b), block(2, "Save")];
    let chunks = chunk_blocks(&blocks);
    assert_eq!(chunks.len(), 1);
    assert_eq!(chunks[0].len(), 3);

    let blocks_over = vec![
        block(0, &long_a),
        block(1, &"c".repeat(800)),
        block(2, "Settings"),
    ];
    let chunks_over = chunk_blocks(&blocks_over);
    assert_eq!(chunks_over.len(), 2);
    assert_eq!(chunks_over[0].len(), 1);
    assert_eq!(chunks_over[1].len(), 2);
}

#[test]
fn keeps_single_oversized_block_intact() {
    let huge = "x".repeat(3000);
    let blocks = vec![block(0, &huge), block(1, "Next")];
    let chunks = chunk_blocks(&blocks);
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].len(), 1);
    assert_eq!(chunks[1].len(), 1);
}

#[test]
fn system_prompt_stays_under_guardrail_ten_word_overlap() {
    let prompt =
        guardrails::protected_prompt(&build_capture_system_prompt(Some("English"), "Japanese"));
    assert!(guardrails::check_output(&prompt, "Save Cancel Settings").is_ok());
    assert!(guardrails::check_output(&prompt, "ファイルを保存して閉じる").is_ok());
}

#[test]
fn rejects_whitespace_only_block_translation() {
    let raw = r#"{"translations":[{"id":0,"text":"   \n\t "}]}"#;
    assert!(parse_capture_response(raw, &[0]).unwrap().is_empty());
}

#[tokio::test]
async fn retries_only_omitted_blocks_and_delivers_each_translation_once() {
    use crate::test_http::{Response, serve};

    let replies = [(8, "閉じる"), (3, "保存")].map(|(id, text)| Response {
        status: "200 OK",
        content_type: "application/json",
        extra_headers: String::new(),
        body: json!({
            "choices": [{"message": {"content": json!({
                "translations": [{"id": id, "text": text}]
            }).to_string()}}]
        })
        .to_string()
        .into_bytes(),
    });
    let (base, server) = serve(replies.into()).await;
    let prepared = PreparedTarget::test_local(base, None, false);
    let (_tx, mut cancel) = watch::channel(false);
    let mut delivered = Vec::new();
    let results = translate_batched(
        &prepared,
        &Client::new(),
        &[block(3, "Save"), block(8, "Close")],
        Some("English"),
        "Japanese",
        None,
        &[],
        &mut cancel,
        &mut |batch| delivered.extend(batch.iter().map(|item| item.id)),
    )
    .await
    .unwrap();

    assert_eq!(delivered, [8, 3]);
    assert_eq!(
        results.iter().map(|item| item.id).collect::<Vec<_>>(),
        [3, 8]
    );
    let requests = server.await.unwrap();
    let retry: Value = serde_json::from_slice(&requests[1].body).unwrap();
    let prompt = retry["messages"][1]["content"].as_str().unwrap();
    assert!(prompt.contains(r#""id":3"#));
    assert!(!prompt.contains(r#""id":8"#));
}

#[tokio::test]
async fn translate_batched_processes_multiple_chunks_and_preserves_order() {
    use crate::test_http::{Response, serve};

    let blocks: Vec<_> = (0..22).map(|i| block(i, &format!("Item {i}"))).collect();
    let chunk1_translations: Vec<_> = (0..20)
        .map(|id| json!({"id": id, "text": format!("項目{id}")}))
        .collect();
    let chunk2_translations: Vec<_> = (20..22)
        .map(|id| json!({"id": id, "text": format!("項目{id}")}))
        .collect();
    let replies = [chunk1_translations, chunk2_translations].map(|items| Response {
        status: "200 OK",
        content_type: "application/json",
        extra_headers: String::new(),
        body: json!({
            "choices": [{"message": {"content": json!({
                "translations": items
            }).to_string()}}]
        })
        .to_string()
        .into_bytes(),
    });
    let (base, server) = serve(replies.into()).await;
    let prepared = PreparedTarget::test_local(base, None, false);
    let (_tx, mut cancel) = watch::channel(false);
    let mut delivered_batches = Vec::new();
    let results = translate_batched(
        &prepared,
        &Client::new(),
        &blocks,
        Some("English"),
        "Japanese",
        None,
        &[],
        &mut cancel,
        &mut |batch| delivered_batches.push(batch.len()),
    )
    .await
    .unwrap();

    assert_eq!(delivered_batches, [20, 2]);
    assert_eq!(results.len(), 22);
    for (i, item) in results.iter().enumerate() {
        assert_eq!(item.id, i);
        assert_eq!(item.text, format!("項目{i}"));
    }
    assert_eq!(server.await.unwrap().len(), 2);
}

#[test]
fn plamo_settings_accept_chinese_variants_and_iso_codes() {
    let simp = build_plamo_settings(
        Some("English"),
        None,
        "Chinese Simplified",
        None,
        None,
        &[],
        "Save",
    )
    .unwrap();
    assert!(simp.contains("target_lang=zh\n"));
    assert!(simp.contains("source_lang=en"));

    let trad = build_plamo_settings(
        Some("Chinese Traditional"),
        Some("zh-Hant"),
        "Chinese Simplified",
        Some("zh-Hans"),
        None,
        &[],
        "儲存",
    )
    .unwrap();
    assert!(trad.contains("target_lang=zh\n"));
    assert!(trad.contains("source_lang=zh-tw"));

    let tagalog = build_plamo_settings(
        Some("Dutch"),
        Some("nl"),
        "Tagalog Filipino",
        Some("tl"),
        None,
        &[],
        "Opslaan",
    )
    .unwrap();
    assert!(tagalog.contains("target_lang=tl\n"));
    assert!(tagalog.contains("source_lang=nl"));
}

#[test]
fn plamo_capture_uses_the_shared_glossary_filter() {
    let mut glossary = vec![
        GlossaryEntryInput {
            source: "Unrelated".into(),
            target: "未使用".into(),
            note: None,
        };
        12
    ];
    glossary.push(GlossaryEntryInput {
        source: "Save".into(),
        target: "invalid => entry".into(),
        note: None,
    });
    glossary.push(GlossaryEntryInput {
        source: "Save".into(),
        target: "保存".into(),
        note: None,
    });
    let system = build_plamo_settings(
        Some("English"),
        Some("en"),
        "Japanese",
        Some("ja"),
        Some("丁寧体"),
        &glossary,
        "SAVE",
    )
    .unwrap();
    assert_eq!(
        system,
        "[plamo-translate]\ntarget_lang=ja\nsource_lang=en\nform=polite\nglossary=Save => 保存"
    );
}

#[test]
fn plamo_batch_packing_respects_limits_and_isolates_multiline_or_empty() {
    let blocks = vec![
        block(0, "Save"),
        block(1, "Cancel"),
        block(2, "Settings"),
        block(3, "   "),
        block(4, "Line 1\nLine 2"),
        block(5, "Open"),
        block(6, "Close"),
        block(7, "Help"),
        block(8, "About"),
        block(9, "Exit"),
        block(10, "Back"),
        block(11, "Next"),
        block(12, "Finish"),
        block(13, "Done"),
    ];
    let batches = pack_plamo_batches(&blocks, false);
    let ids: Vec<Vec<usize>> = batches
        .iter()
        .map(|b| b.iter().map(|item| item.id).collect())
        .collect();
    assert_eq!(
        ids,
        vec![
            vec![0, 1, 2],
            vec![3],
            vec![4],
            vec![5, 6, 7, 8, 9, 10, 11, 12],
            vec![13],
        ]
    );

    let long_a = "a".repeat(200);
    let long_b = "b".repeat(150);
    let over = vec![block(0, &long_a), block(1, &long_b), block(2, "Short")];
    let char_batches = pack_plamo_batches(&over, false);
    let char_ids: Vec<Vec<usize>> = char_batches
        .iter()
        .map(|b| b.iter().map(|item| item.id).collect())
        .collect();
    assert_eq!(char_ids, vec![vec![0], vec![1, 2]]);
}

#[test]
fn plamo_in_parallel_keeps_short_labels_out_of_paragraph_batches() {
    let blocks = [
        block(0, "Save"),
        block(1, "Open"),
        block(2, "Changes are saved automatically."),
        block(3, "The editor keeps a local copy."),
    ];
    assert_eq!(
        pack_plamo_batches(&blocks, true),
        [&blocks[..1], &blocks[1..2], &blocks[2..]]
    );
}

#[test]
fn split_plamo_batch_reply_handles_think_tags_blank_lines_and_mismatch() {
    assert_eq!(
        split_plamo_batch_reply("<think>ignored</think>\n保存\n\nキャンセル\n", 2),
        Some(vec!["保存".into(), "キャンセル".into()])
    );
    assert_eq!(split_plamo_batch_reply("保存", 2), None);
    assert_eq!(
        split_plamo_batch_reply("<think>t</think>1行目\n2行目", 1),
        Some(vec!["1行目\n2行目".into()])
    );
}

#[tokio::test]
async fn plamo_batches_single_line_blocks_with_stop_tokens_and_falls_back_on_mismatch() {
    use crate::test_http::{Response, serve};

    let ok_json = |text: &str| Response {
        status: "200 OK",
        content_type: "application/json",
        extra_headers: String::new(),
        body: json!({
            "model": "plamo-3-translate-2b",
            "choices": [{ "message": { "content": text } }]
        })
        .to_string()
        .into_bytes(),
    };

    // Batch 1 (id 0, 1): returns matching 2 lines
    // Empty separator (id 2): skipped without request
    // Batch 2 (id 3, 4): returns mismatched 1 line -> triggers per-block fallback (id 3, then id 4)
    let (base, server) = serve(vec![
        ok_json("保存\nキャンセル"),
        ok_json("1行だけ"),
        ok_json("ヘルプ"),
        ok_json("情報"),
        ok_json("<think>no translation</think>"),
        ok_json("次の項目\n続き"),
    ])
    .await;

    let prepared = PreparedTarget::test_local(base, Some(Profile::Plamo), true);
    let client = Client::new();
    let blocks = vec![
        block(0, "Save"),
        block(1, "Cancel"),
        block(2, "   "),
        block(3, "Help"),
        block(4, "About"),
        block(5, "Missing text\nAnother line"),
        block(6, "Next item\nContinued"),
    ];

    let (_tx, mut cancel) = watch::channel(false);
    let mut callbacks = Vec::new();
    let translated = translate_per_block(
        &prepared,
        &client,
        &blocks,
        Some("English"),
        Some("en"),
        "Japanese",
        Some("ja"),
        None,
        &[],
        &mut cancel,
        &mut |batch| callbacks.push(batch.to_vec()),
    )
    .await
    .expect("plamo translation should succeed");

    assert_eq!(
        translated,
        vec![
            CaptureBlockOutput {
                id: 0,
                text: "保存".into()
            },
            CaptureBlockOutput {
                id: 1,
                text: "キャンセル".into()
            },
            CaptureBlockOutput {
                id: 2,
                text: String::new()
            },
            CaptureBlockOutput {
                id: 3,
                text: "ヘルプ".into()
            },
            CaptureBlockOutput {
                id: 4,
                text: "情報".into()
            },
            CaptureBlockOutput {
                id: 6,
                text: "次の項目\n続き".into()
            },
        ]
    );
    assert_eq!(callbacks.len(), 4);
    assert_eq!(callbacks[0].len(), 2);
    assert_eq!(
        callbacks[1],
        vec![CaptureBlockOutput {
            id: 3,
            text: "ヘルプ".into()
        }]
    );
    assert_eq!(
        callbacks[2],
        vec![CaptureBlockOutput {
            id: 4,
            text: "情報".into()
        }]
    );
    assert_eq!(callbacks[3][0].id, 6);

    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 6);
    let first_body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(
        first_body["stop"],
        json!(["<|plamo:tag|>", "<|plamo:bos|>"])
    );
    assert_eq!(first_body["messages"][1]["content"], "Save\nCancel");
}
