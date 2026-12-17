use super::*;

#[tokio::test]
async fn finds_tts_on_later_pages_and_preserves_query() {
    use crate::test_http::{Response, serve};

    let (base, server) = serve(vec![
        Response::json(
            "200 OK",
            json!({
                "models": [{"name": "models/chat"}], "nextPageToken": "second"
            }),
        ),
        Response::json(
            "200 OK",
            json!({
                "models": [{"name": "models/gemini-test-tts"}]
            }),
        ),
    ])
    .await;
    let models = list_models(
        ProviderClient {
            client: &reqwest::Client::new(),
            headers: &reqwest::header::HeaderMap::new(),
            query: &[("key".into(), "test".into())],
            auth_mode: crate::byok::types::AuthMode::Default,
        },
        &base,
    )
    .await
    .unwrap();
    assert_eq!(models.len(), 2);
    assert_eq!(models[1].id, "gemini-test-tts");
    let requests = server.await.unwrap();
    assert!(requests[1].head.contains("key=test&pageToken=second"));
}

#[test]
fn parses_gemini_models_and_strips_prefix() {
    let val = json!({
        "models": [
            {
                "name": "models/gemini-2.5-flash",
                "displayName": "Gemini 2.5 Flash",
                "inputTokenLimit": 1048576,
                "supportedGenerationMethods": ["generateContent", "countTokens"]
            },
            {
                "name": "models/text-embedding-004",
                "supportedGenerationMethods": ["embedContent"]
            }
        ]
    });
    let parsed = parse_gemini_models(&val).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].id, "gemini-2.5-flash");
    assert_eq!(parsed[0].name.as_deref(), Some("Gemini 2.5 Flash"));
    assert_eq!(
        parsed[1].metadata["supportedGenerationMethods"][0],
        "embedContent"
    );
}

#[test]
fn skips_question_answer_only_by_capability_not_model_id() {
    let parsed = parse_gemini_models(&json!({"models": [
        {"name":"models/new-question-answerer","supportedGenerationMethods":["generateAnswer"]},
        {"name":"models/new-support","supportedGenerationMethods":["generateAnswer","generateContent"]},
        {"name":"models/aqa","supportedGenerationMethods":["generateContent"]},
        {"name":"models/unknown-model"},
        {"name":"models/qa-and-speech","supportedGenerationMethods":["generateAnswer","synthesizeSpeech"]},
        {"name":"models/other-unsupported","supportedGenerationMethods":["embedContent"]}
    ]})).unwrap();
    assert_eq!(
        parsed.into_iter().map(|row| row.id).collect::<Vec<_>>(),
        [
            "new-support",
            "aqa",
            "unknown-model",
            "qa-and-speech",
            "other-unsupported",
        ]
    );
}
