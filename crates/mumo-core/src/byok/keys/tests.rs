use super::*;

#[test]
fn decodes_configurate_and_legacy_api_keys() {
    let key = "AQ.synthetic-provider-key";
    assert_eq!(
        decode_keyring_api_key(serde_json::to_string(key).unwrap()).as_deref(),
        Some(key)
    );
    assert_eq!(
        decode_keyring_api_key(format!(" {key} ")).as_deref(),
        Some(key)
    );
    assert_eq!(decode_keyring_api_key(r#""""#.to_owned()), None);
}

#[cfg(windows)]
#[test]
#[ignore = "uses a temporary Windows credential"]
fn configurate_keyring_value_round_trips_on_windows() {
    let service = format!("dev.crystaworld.mumo.test.{}", std::process::id());
    let entry = Entry::new(&service, "fixture/api-key").unwrap();
    let key = "AQ.synthetic-provider-key";
    entry
        .set_password(&serde_json::to_string(key).unwrap())
        .unwrap();
    let stored = entry.get_password();
    entry.delete_credential().unwrap();
    assert_eq!(
        decode_keyring_api_key(stored.unwrap()).as_deref(),
        Some(key)
    );
}
