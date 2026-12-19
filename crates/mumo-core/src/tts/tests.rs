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

#[test]
fn delayed_interrupt_does_not_cancel_replay() {
    let service = Service::default();
    let first = service.begin("speech-1".into()).unwrap();
    service.stop(first.id.clone());
    let replay = service.begin("speech-2".into()).unwrap();
    service.stop(first.id.clone());
    service.finish(&first);
    assert!(first.is_cancelled());
    assert!(!replay.is_cancelled());
    service.stop(replay.id.clone());
    assert!(replay.is_cancelled());
}

#[test]
fn playback_registers_before_the_worker_polls_and_can_be_interrupted() {
    let service = Arc::new(Service::default());
    let request = Request {
        id: "speech-1".into(),
        connection: Connection {
            id: "system".into(),
            name: "System".into(),
            kind: Engine::System,
            url: None,
            model: None,
        },
        gemini_provider_id: None,
        voice_id: "voice".into(),
        text: "Test".into(),
        language: "en".into(),
        rate: 1.0,
    };
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let pending = tts_start(&service, request, tx);
    assert!(service.begin("speech-1".into()).is_none());
    let replacement = service.begin("speech-2".into()).unwrap();
    tts_stop(&service, "speech-1".into()).unwrap();
    assert!(!replacement.is_cancelled());
    drop(pending);
}
