use super::*;
use crate::tts::engine::Engine;

fn connection(kind: Engine, url: &str) -> Connection {
    Connection {
        id: "test".into(),
        name: "test".into(),
        kind,
        url: Some(url.into()),
        model: None,
    }
}

#[test]
fn editor_and_runtime_share_parsing_and_loopback_rules() {
    for raw in [
        "http://localhost",
        "http://[::1]:8080/v1",
        "http://127.0.0.2",
    ] {
        assert!(Address::LocalHttp.accepts(raw));
        assert!(Address::Http.accepts(raw));
    }
    for raw in [
        "http://example.com",
        "http://localhost?query",
        "http://user@localhost",
        "http://localhost/#test",
        "http://localhost/a b",
        "file://localhost/",
    ] {
        assert!(!Address::Http.accepts(raw));
        assert!(!Address::LocalHttp.accepts(raw));
    }
    assert!(Address::Http.accepts("https://example.com/v1"));
    assert!(!Address::LocalHttp.accepts("https://localhost"));
    let saved = connection(Engine::Coeiroink, "https://localhost");
    assert!(endpoint(&saved, &["v1", "speakers"]).is_ok());
}

#[test]
fn local_http_rejects_non_loopback_urls() {
    let https_remote = connection(Engine::Coeiroink, "https://example.com");
    assert!(endpoint(&https_remote, &["v1", "speakers"]).is_err());

    let http_remote = connection(Engine::Coeiroink, "http://192.168.1.10:50032");
    assert!(endpoint(&http_remote, &["v1", "speakers"]).is_err());

    let local_ip = connection(Engine::Coeiroink, "http://127.0.0.1:50032");
    assert_eq!(
        endpoint(&local_ip, &["v1", "speakers"]).unwrap().as_str(),
        "http://127.0.0.1:50032/v1/speakers"
    );

    let local_host = connection(Engine::Coeiroink, "http://localhost:50032");
    assert_eq!(
        endpoint(&local_host, &["v1", "speakers"]).unwrap().as_str(),
        "http://localhost:50032/v1/speakers"
    );
}

#[test]
fn remote_http_allows_https_and_rejects_remote_plain_http() {
    let https_remote = connection(Engine::SpeechApi, "https://example.com/v1");
    assert_eq!(
        endpoint(&https_remote, &["audio", "speech"])
            .unwrap()
            .as_str(),
        "https://example.com/v1/audio/speech"
    );

    let http_remote = connection(Engine::SpeechApi, "http://example.com/v1");
    assert!(endpoint(&http_remote, &["audio", "speech"]).is_err());
}
