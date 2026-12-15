use super::*;

#[test]
fn edit_key_rejects_invalid_ids_before_accessing_the_credential_store() {
    let id = "../provider";
    let error = validate_id(id).unwrap_err();
    assert_eq!(tts_read_key(id.into()).err(), Some(error));
}

#[test]
fn stopped_id_cannot_start_after_ipc_reordering() {
    let service = Service::default();
    service.stop("first".into());
    assert!(service.begin("first".into()).is_none());
    assert!(service.begin("second".into()).is_some());
}

#[test]
fn finishing_an_old_job_cannot_clear_a_new_job() {
    let service = Service::default();
    let first = service.begin("first".into()).unwrap();
    let second = service.begin("second".into()).unwrap();
    assert!(first.is_cancelled());
    service.finish(&first);
    service.stop("second".into());
    assert!(second.is_cancelled());
}
