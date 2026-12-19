use super::*;

#[tokio::test]
async fn image_only_translation_sends_original_bytes_to_the_selected_model() {
    let (base, server) = serve(vec![stream(&[
        r#"{"sourceText":"Hello","translation":"こんにちは","sourceLanguage":"English","notes":[]}"#,
    ])]).await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut turn = input(&base, "translate", "");
    turn.auto_mode = true;
    turn.attachment = Some(png_attachment());

    let result = byok_run_turn(&paths, turn, unbounded_channel().0)
        .await
        .unwrap();
    assert_eq!(result.resolved_mode, ModeId::Translate);
    assert!(!result.switch_ui_mode);
    assert_eq!(result.model_ref, "fixture:fixture-model");
    let reply = serde_json::to_value(result.reply).unwrap();
    assert_eq!(reply["sourceText"], "Hello");
    assert_eq!(reply["detectedLanguage"], "英語");
    assert_eq!(reply["text"], "こんにちは");

    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 1);
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    let user = &body["messages"][1];
    assert_eq!(user["role"], "user");
    assert_eq!(
        user["content"][1]["image_url"]["url"],
        format!("data:image/png;base64,{PNG}")
    );
}

#[tokio::test]
async fn image_without_recognized_text_returns_an_error() {
    let (base, server) = serve(vec![stream(&[
        r#"{"sourceText":"  ","translation":"","sourceLanguage":null,"notes":[]}"#,
    ])])
    .await;
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut turn = input(&base, "translate", "");
    turn.attachment = Some(png_attachment());
    let error = byok_run_turn(&paths, turn, unbounded_channel().0)
        .await
        .expect_err("a blank transcription must not produce a translation");
    assert_eq!(
        error,
        "HARNESS_PARSE_ERROR:画像から文字を読み取れませんでした。"
    );
    assert_eq!(server.await.unwrap().len(), 1);
}

#[tokio::test]
async fn talk_sends_attachments_to_the_selected_model_without_rerouting() {
    let pdf = "JVBERi0xLjcK";
    for (file, path, url, with_quote) in [
        (
            png_attachment(),
            "/messages/1/content/1/image_url/url",
            format!("data:image/png;base64,{PNG}"),
            true,
        ),
        (
            serde_json::from_value(
                json!({"name": "notes.pdf", "mimeType": "application/pdf", "data": pdf}),
            )
            .unwrap(),
            "/messages/1/content/1/file/file_data",
            format!("data:application/pdf;base64,{pdf}"),
            false,
        ),
    ] {
        let (base, server) = serve(vec![stream(&["ファイルを確認しました。"])]).await;
        let root = tempfile::tempdir().unwrap();
        let paths = paths(root.path());
        let mut turn = input(&base, "talk", "この資料を訳して");
        turn.auto_mode = true;
        if !with_quote {
            turn.quote = None;
        }
        turn.attachment = Some(file);
        let result = byok_run_turn(&paths, turn, unbounded_channel().0)
            .await
            .unwrap();
        assert_eq!(result.resolved_mode, ModeId::Talk);
        assert!(!result.switch_ui_mode);
        let reply = serde_json::to_value(result.reply).unwrap();
        assert_eq!(reply["markdown"], "ファイルを確認しました。");
        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 1);
        let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert_eq!(
            body.pointer(path).and_then(Value::as_str),
            Some(url.as_str())
        );
        assert!(
            body["messages"][1]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("この資料を訳して")
        );
    }
}
