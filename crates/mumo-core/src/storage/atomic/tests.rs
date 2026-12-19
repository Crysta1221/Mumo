use super::*;

#[test]
fn streamed_json_preserves_format_and_failed_writes_preserve_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    let value = serde_json::json!({"text": "日本語\n".repeat(8192)});
    write_json(&path, &value).unwrap();
    let mut expected = serde_json::to_vec_pretty(&value).unwrap();
    expected.push(b'\n');
    assert_eq!(fs::read(&path).unwrap(), expected);

    let failed = write_with(&path, |file| {
        file.write_all(b"partial")?;
        Err(io::Error::other("interrupted save"))
    });
    assert!(failed.is_err());
    assert_eq!(fs::read(path).unwrap(), expected);
}
