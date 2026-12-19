use super::*;

#[test]
fn image_requests_reuse_the_saved_payload_and_validate_retries() {
    let file = Attachment {
        pdf: None,
        sensitive: false,
        name: "test.png".into(),
        mime: "image/png",
        bytes: b"\x89PNG\r\n\x1a\n".to_vec(),
    };
    let mut metadata = file.metadata("session", "message");
    assert_eq!(metadata["data"], "iVBORw0KGgo=");
    assert!(image_input(&metadata, false).is_ok());
    assert!(image_input(&metadata, true).is_ok());
    metadata["data"] = json!("!!!");
    assert!(image_input(&metadata, true).is_err());
}

#[test]
fn pdf_metadata_uses_the_session_storage_reference() {
    let attachment = Attachment {
        pdf: None,
        sensitive: false,
        name: "source.pdf".into(),
        mime: "application/pdf",
        bytes: b"%PDF-1.4".to_vec(),
    };
    let metadata = attachment.metadata("session", "message");
    let location: PdfLocation = serde_json::from_value(metadata["storage"].clone()).unwrap();
    assert_eq!(location.session_id, "session");
    assert_eq!(location.message_id, "message");
}

#[test]
fn text_attachments_preserve_utf8_and_reject_binary_or_blank_files() {
    for ext in ["MD", "txt", "rs", "json", "csv", "srt", "xml", "yaml"] {
        assert_eq!(
            path_mime(Path::new(&format!("example.{ext}"))),
            Some("text/plain")
        );
    }
    let source = "見出し\r\n\r\n```rust\r\nmod tests;\r\n```\r\n終端";
    let mut bytes = format!("\u{feff}{source}").into_bytes();
    text::validate(&mut bytes).unwrap();
    assert_eq!(bytes, source.as_bytes());
    for mut invalid in [vec![255], vec![0, 1], vec![], b" \r\n".to_vec()] {
        assert!(text::validate(&mut invalid).is_err());
    }
}

#[test]
fn text_document_boundaries_and_splitting_are_lossless() {
    assert!(!text::large(&"文".repeat(3000)));
    assert!(!text::large(&"x\n".repeat(80)));
    assert!(text::large(&"x\n".repeat(81)));
    for input in [
        "😀".repeat(3001),
        "abc\r\n\r\n".repeat(900),
        "\t長文 123\n".repeat(900),
    ] {
        assert!(text::large(&input));
        let chunks = text::chunks(&input);
        assert!(
            chunks
                .iter()
                .all(|part| !part.is_empty() && part.chars().count() <= 3000)
        );
        assert_eq!(chunks.concat(), input);
    }
}

#[test]
fn sensitive_names_require_confirmation() {
    for name in [
        ".env",
        ".env.local",
        "ID_RSA",
        "private.key",
        "credentials.json",
        "key.PFX",
        "id_ed25519",
    ] {
        assert!(
            prepare(name.into(), "text/plain", b"test".to_vec())
                .unwrap()
                .sensitive,
            "{name}"
        );
    }
}

#[test]
fn sensitive_content_requires_confirmation_without_losing_text() {
    for line in [
        "-----BEGIN OPENSSH PRIVATE KEY-----",
        "API_KEY=example-test-value",
        "AWS_SECRET_ACCESS_KEY=example-test-value",
        r#"{"client_secret":"example-test-value"}"#,
        "Authorization: Bearer example-example-example",
        "postgres://user:example@localhost/db",
        "社外秘\nテスト",
    ] {
        let file = clipboard_text(line.into()).unwrap();
        assert!(file.sensitive);
        assert_eq!(file.text(), Some(line));
        assert!(
            prepare("note.md".into(), "text/plain", line.as_bytes().to_vec())
                .unwrap()
                .sensitive
        );
    }
    for body in [
        "Read the API key from the environment.",
        "# How to reset a password",
        "日本語\n```rust\nmod tests;\n```",
    ] {
        let file = clipboard_text(body.to_string()).unwrap();
        assert!(!file.sensitive);
        assert_eq!(file.text(), Some(body));
    }
}

#[test]
fn invalid_formats_never_produce_a_sendable_attachment() {
    for file in ["app.exe", "archive.ZIP", "sheet.xlsx", "clip.mp4"] {
        assert_eq!(
            load_path(Path::new(file), Mode::Translate).err(),
            Some(unsupported())
        );
    }
    for (mime, bytes) in [
        ("text/plain", b"abc\x00def".as_slice()),
        ("text/plain", b"\x01\x02"),
        ("text/plain", b"\xffbad"),
        ("text/plain", b"%PDF-1.4"),
        ("application/pdf", b"plain text"),
        ("image/jpeg", b"fake"),
        ("image/png", b"\x89PNG\r\n\x1a\n"),
    ] {
        assert_eq!(
            prepare("sample".into(), mime, bytes.to_vec()).err(),
            Some(unsupported())
        );
    }
    assert_eq!(path_mime(Path::new("README")), Some("text/plain"));
}
