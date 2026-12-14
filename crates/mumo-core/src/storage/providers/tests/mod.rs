use super::*;
use serde_json::json;

#[test]
fn failed_provider_edits_preserve_files_and_skip_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProviderStore::new(&AppPaths::new(dir.path(), dir.path()));
    let old = ProviderFile::new("p".into(), "Demo".into(), "gemini".into(), "old".into());
    let mut edit = old.clone();
    edit.base_url = "new".into();
    let fail = || Err(io::Error::other("key unavailable"));
    assert!(store.save_edit(&edit, None, true, fail).is_err());
    assert!(store.list_ids().unwrap().is_empty());
    store.save(&old).unwrap();
    assert!(store.save_edit(&edit, Some(&old), true, fail).is_err());
    assert_eq!(store.load("p").unwrap(), old);
    store.save_if_current(&edit, &old).unwrap();
    let reject = || store.save_edit(&edit, Some(&old), true, || panic!("unexpected key update"));
    assert!(reject().is_err());
    assert_eq!(store.load("p").unwrap(), edit);
    let path = store.path("p").unwrap();
    fs::write(&path, b"{broken").unwrap();
    assert!(reject().is_err());
    assert_eq!(fs::read(&path).unwrap(), b"{broken");
    fs::remove_file(&path).unwrap();
    assert!(reject().is_err());
    assert!(!path.exists());
}

#[test]
fn failed_cleanup_restores_the_provider_for_retry() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProviderStore::new(&AppPaths::new(dir.path(), dir.path()));
    let provider = ProviderFile::new(
        "demo".into(),
        "Example".into(),
        "gemini".into(),
        String::new(),
    );
    store.save(&provider).unwrap();
    assert!(
        store
            .delete_with_cleanup("demo", || Err(io::Error::other("keyring unavailable")))
            .is_err()
    );
    assert_eq!(store.load("demo").unwrap(), provider);
    store.delete_with_cleanup("demo", || Ok(())).unwrap();
    assert!(store.list_ids().unwrap().is_empty());
    assert!(
        store
            .delete_with_cleanup("demo", || panic!("must not touch credentials"))
            .is_err()
    );
}

#[test]
fn editor_rejects_duplicate_names_without_overwriting_providers() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let store = ProviderStore::new(&paths);
    let provider = ProviderFile::new(
        "first".into(),
        "Example".into(),
        "openai".into(),
        String::new(),
    );
    store.save(&provider).unwrap();
    let mut other = ProviderFile {
        id: "second".into(),
        name: " example ".into(),
        ..provider.clone()
    };
    assert!(!store.save_with_unique_name(&other, true).unwrap());
    assert_eq!(store.list_ids().unwrap(), ["first"]);

    store.save(&other).unwrap();
    other.enabled = false;
    assert!(store.save_with_unique_name(&other, false).unwrap());
    other.name = "Distinct".into();
    assert!(store.save_with_unique_name(&other, false).unwrap());
    let mut renamed = provider.clone();
    renamed.name = "distinct".into();
    assert!(!store.save_with_unique_name(&renamed, false).unwrap());
    assert_eq!(store.load("first").unwrap(), provider);
    assert_eq!(store.load("second").unwrap(), other);
}

#[test]
fn a_stale_catalog_cannot_overwrite_or_recreate_a_provider() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let store = ProviderStore::new(&paths);
    let provider = ProviderFile::new(
        "example".into(),
        "Example".into(),
        "openai".into(),
        "https://example.com".into(),
    );
    store.save(&provider).unwrap();

    let refreshed = vec![serde_json::json!({"id": "new-model"})];
    assert!(
        store
            .replace_models_if_unchanged(&provider, refreshed.clone())
            .unwrap()
    );
    let previous = store.load("example").unwrap();
    let mut edited = previous.clone();
    edited.enabled = false;
    store.save(&edited).unwrap();

    assert!(
        !store
            .replace_models_if_unchanged(&previous, Vec::new())
            .unwrap()
    );
    assert_eq!(store.load("example").unwrap(), edited);
    store.delete("example").unwrap();
    assert!(
        !store
            .replace_models_if_unchanged(&edited, refreshed)
            .unwrap()
    );
    assert!(store.list_ids().unwrap().is_empty());
}

#[test]
fn preserves_provider_metadata_and_keeps_credentials_out_of_json() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(directory.path(), directory.path());
    let store = ProviderStore::new(&paths);
    let path = paths.providers_dir().join("openai.json");
    let mut original = json!({
        "id": "openai",
        "name": "OpenAI",
        "kind": "openai",
        "baseUrl": "https://api.openai.com/v1",
        "enabled": true,
        "models": [{"id": "model", "contextWindow": null, "futureDetail": "keep"}],
        "apiKey": null,
        "futureDetail": {"include": true}
    });
    atomic::write_json(&path, &original).unwrap();
    let provider = store.load("openai").unwrap();
    store.save(&provider).unwrap();
    assert_eq!(atomic::read_json::<Value>(&path).unwrap(), original);
    original["apiKey"] = json!("secret");
    atomic::write_json(&path, &original).unwrap();
    store.save(&store.load("openai").unwrap()).unwrap();
    assert_eq!(
        atomic::read_json::<Value>(&path).unwrap()["apiKey"],
        Value::Null
    );
    assert!(store.load("../openai").is_err());
}
