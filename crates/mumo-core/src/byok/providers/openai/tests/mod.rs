use super::*;

fn target_with_profile(local_profile: Option<Profile>) -> PreparedTarget {
    PreparedTarget {
        provider_id: "mumo-local".into(),
        model: "test-model".into(),
        translation_only: local_profile.is_some_and(Profile::translation_only),
        kind: ProviderKind::ManagedLocal,
        auth_mode: AuthMode::Default,
        base_url: "http://127.0.0.1:0/v1".into(),
        headers: HeaderMap::new(),
        query: Vec::new(),
        local_server: None,
        local_profile,
    }
}

#[test]
fn apply_local_profile_options_sets_stop_and_thinking_flags() {
    let mut plamo_body = json!({});
    apply_local_profile_options(&target_with_profile(Some(Profile::Plamo)), &mut plamo_body);
    assert_eq!(
        plamo_body["stop"],
        json!(["<|plamo:tag|>", "<|plamo:bos|>"])
    );
    assert!(plamo_body.get("chat_template_kwargs").is_none());

    let mut index_body = json!({});
    apply_local_profile_options(&target_with_profile(Some(Profile::Index)), &mut index_body);
    assert_eq!(
        index_body["chat_template_kwargs"],
        json!({ "enable_thinking": false })
    );
    assert!(index_body.get("stop").is_none());

    let mut chat_body = json!({});
    apply_local_profile_options(&target_with_profile(Some(Profile::Chat)), &mut chat_body);
    assert_eq!(chat_body, json!({}));

    let mut none_body = json!({});
    apply_local_profile_options(&target_with_profile(None), &mut none_body);
    assert_eq!(none_body, json!({}));
}

#[test]
fn oauth_stream_request_omits_unsupported_siwc_fields_and_uses_instructions() {
    let mut target = target_with_profile(None);
    target.kind = ProviderKind::Openai;
    target.auth_mode = AuthMode::OAuth;
    target.base_url = crate::byok::types::OPENAI_OFFICIAL_BASE_URL.into();
    target.model = "gpt-5.4".into();

    let attempts = stream_attempts(&target, "Translate to Japanese.", "Hello", Some(0.3));
    assert_eq!(attempts.len(), 1);
    let attempt = &attempts[0];
    assert_eq!(attempt.url, "https://api.openai.com/v1/responses");
    assert_eq!(attempt.format, StreamFormat::OpenAiResponses);
    assert_eq!(attempt.body["store"], json!(false));
    assert_eq!(attempt.body["stream"], json!(true));
    assert_eq!(
        attempt.body["instructions"],
        json!("Translate to Japanese.")
    );
    assert_eq!(
        attempt.body["input"],
        json!([{ "role": "user", "content": "Hello" }])
    );
    for forbidden in SIWC_UNSUPPORTED_FIELDS {
        assert!(
            attempt.body.get(*forbidden).is_none(),
            "SIWC unsupported field `{forbidden}` must not be sent"
        );
    }
}

#[test]
fn parse_openai_models_filters_visibility_and_preserves_server_order() {
    let payload = json!({
        "models": [
            { "slug": "gpt-6.2-sol", "display_name": "GPT-6.2 Sol", "visibility": "list" },
            { "slug": "hidden-internal", "display_name": "Hidden", "visibility": "hide" },
            { "slug": "gpt-5.4-mini", "display_name": "GPT-5.4 Mini", "visibility": "list" },
            { "slug": "aaa-last-model", "display_name": "AAA Last", "visibility": "list" }
        ]
    });
    let parsed = parse_openai_models(&payload).unwrap();
    let ids: Vec<&str> = parsed.iter().map(|m| m.id.as_str()).collect();
    let names: Vec<Option<&str>> = parsed.iter().map(|m| m.name.as_deref()).collect();
    assert_eq!(ids, vec!["gpt-6.2-sol", "gpt-5.4-mini", "aaa-last-model"]);
    assert_eq!(
        names,
        vec![Some("GPT-6.2 Sol"), Some("GPT-5.4 Mini"), Some("AAA Last")]
    );
}
