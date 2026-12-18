use super::*;
use crate::{
    byok::{
        models::{classify::classify_with_catalog, reconcile_with_catalog},
        types::ProviderKind,
    },
    storage::ProviderModel,
    test_http::{Response, serve},
};
use serde_json::json;

fn feed(output: &str) -> Value {
    json!({
        "google":{"id":"google","models":{
            "new-model":{"id":"new-model","modalities":{"input":["text","image"], "output":[output]},
                "speechSynthesis":true, "status":"retired"},
            "invalid":{"id":"invalid", "modalities":{"input":null,"output":["text"]}},
            "alias":{"id":"different", "modalities":{"input":["text"],"output":["text"]}}
        }},
        "other":{"models":false}
    })
}

#[tokio::test]
async fn startup_reuses_disk_and_revalidates_only_when_due() {
    let temp = tempfile::tempdir().unwrap();
    let path = AppPaths::new(temp.path(), temp.path()).models_dev_cache();
    let mut first = Response::json("200 OK", feed("text"));
    first.extra_headers = "ETag: \"v1\"\r\n".into();
    let (url, server) = serve(vec![
        first,
        Response::json("304 Not Modified", Value::Null),
        Response::json("200 OK", feed("audio")),
        Response::json("200 OK", feed("audio")),
    ])
    .await;
    let initial = Catalog::default();
    assert!(initial.refresh(&path, &url, 0).await);
    assert_eq!(
        initial.lookup("gemini", "new-model").unwrap().output,
        ["text"]
    );
    assert!(initial.lookup("gemini", "invalid").is_none());
    assert!(initial.lookup("gemini", "alias").is_none());

    let next = Catalog::default();
    assert!(next.publish(load(&path).unwrap().providers));
    assert!(!next.refresh(&path, &url, MAX_AGE - 1).await);
    assert!(!next.refresh(&path, &url, MAX_AGE).await);
    assert_eq!(load(&path).unwrap().checked_at, MAX_AGE);
    assert!(next.refresh(&path, &url, 2 * MAX_AGE).await);
    assert_eq!(
        next.lookup("gemini", "new-model").unwrap().output,
        ["audio"]
    );
    assert!(!next.refresh(&path, &url, 3 * MAX_AGE).await);

    let requests = server.await.unwrap();
    assert!(
        requests[1]
            .head
            .to_lowercase()
            .contains("if-none-match: \"v1\"")
    );
    assert!(!requests[3].head.to_lowercase().contains("if-none-match"));
    for req in requests {
        let head = req.head.to_lowercase();
        assert!(head.starts_with("get / http/"));
        assert!(
            !head.contains("authorization") && !head.contains("new-model") && req.body.is_empty()
        );
    }
}

#[tokio::test]
async fn failed_updates_preserve_the_last_good_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let path = AppPaths::new(temp.path(), temp.path()).models_dev_cache();
    let (url, server) = serve(vec![
        Response::json("200 OK", feed("text")),
        Response::json("200 OK", feed("unknown")),
        Response::json("200 OK", json!({})),
        Response::json("503 Service Unavailable", feed("audio")),
        Response::redirect("302 Found", "/redirected"),
    ])
    .await;
    let current = Catalog::default();
    assert!(current.refresh(&path, &url, 0).await);
    let original = std::fs::read(&path).unwrap();
    for _ in 0..4 {
        assert!(!current.refresh(&path, &url, MAX_AGE).await);
        assert_eq!(original, std::fs::read(&path).unwrap());
    }
    server.await.unwrap();
    let offline = Catalog::default();
    assert!(offline.refresh(&path, &url, MAX_AGE).await);
    assert_eq!(
        offline.lookup("gemini", "new-model").unwrap().output,
        ["text"]
    );
    std::fs::write(&path, b"broken").unwrap();
    assert!(!offline.refresh(&path, &url, MAX_AGE).await);
    assert!(offline.lookup("gemini", "new-model").is_some());
}

#[test]
fn only_official_endpoints_use_the_supplement_and_provider_claims_win() {
    let base = "https://generativelanguage.googleapis.com/v1beta";
    let mut providers = parse(&serde_json::to_vec(&feed("text")).unwrap()).unwrap();
    let google = providers.get_mut("gemini").unwrap();
    for id in [
        "gemini-3.8-flash-tts",
        "gemini-embedding-2",
        "gemini-2.0-flash",
        "gemini-3.5-flash-lite",
    ] {
        google.insert(
            id.into(),
            Modes {
                input: vec!["text".into()],
                output: vec!["text".into()],
            },
        );
    }
    let current = Catalog::default();
    current.publish(providers);
    let classify = |host, id, metadata| {
        classify_with_catalog(ProviderKind::Gemini, host, id, metadata, &current, None)
    };
    let model = classify(base, "new-model", None);
    assert!(model.text_chat && !model.speech_synthesis && model.lifecycle.is_none());
    assert!(classify("https://example.com", "new-model", None).unverified);
    assert!(
        classify(
            "https://generativelanguage.googleapis.com:8443",
            "new-model",
            None
        )
        .unverified
    );
    assert!(classify(base, "gemini-3.8-flash-tts", None).speech_synthesis);
    assert!(!classify(base, "gemini-embedding-2", None).text_chat);
    assert!(!classify(base, "gemini-2.0-flash", None).text_chat);
    assert_eq!(
        classify(base, "gemini-3.5-flash-lite", None).input,
        ["text"]
    );
    let advertised = json!({"outputModalities":["audio"]});
    let mixed = classify(base, "new-model", Some(&advertised));
    assert_eq!(mixed.output, ["audio"]);
    assert_eq!(mixed.input, ["text", "image"]);
    let blocked = json!({"supportedGenerationMethods":["embedContent"]});
    assert!(!classify(base, "new-model", Some(&blocked)).text_chat);
}

#[test]
fn saved_chat_model_stays_available_without_cache_but_yields_to_fresh_metadata() {
    let base = "https://generativelanguage.googleapis.com/v1beta";
    let model = |id, input, supported| {
        ProviderModel::from(json!({
            "id": id,
            "modalities": {
                "source": "catalog",
                "input": [input],
                "output": ["text"],
                "textChat": true,
                "generationSupported": supported
            }
        }))
    };
    let models = [
        model("new-model", "text", true),
        model("unsupported-new-model", "text", false),
        model("gemini-2.0-flash", "text", true),
        model("gemini-embedding-2", "text", true),
        model("bad-saved-model", "unknown", true),
    ];
    let current = Catalog::default();
    let reconcile = |base| reconcile_with_catalog(ProviderKind::Gemini, base, &models, &current);

    let offline = reconcile(base);
    let selectable = offline[0].as_deref().unwrap();
    assert!(selectable.known_chat() && !selectable.unverified());
    assert_eq!(selectable.source(), Some("catalog"));
    assert!(!offline[1].as_deref().unwrap().known_chat());
    assert!(!offline[1].as_deref().unwrap().generation_supported());
    assert_eq!(offline[2].as_deref().unwrap().lifecycle(), Some("retired"));
    assert!(!offline[2].as_deref().unwrap().known_chat());
    assert!(!offline[3].as_deref().unwrap().known_chat());
    assert!(offline[4].as_deref().unwrap().unverified());
    let custom = reconcile("https://example.com");
    assert!(custom[0].as_deref().unwrap().unverified());

    current.publish(parse(&serde_json::to_vec(&feed("audio")).unwrap()).unwrap());
    let online = reconcile(base);
    assert!(!online[0].as_deref().unwrap().known_chat());
    assert!(online[0].as_deref().unwrap().supports_input("image"));
}
