use super::super::*;

#[test]
fn chatgpt_welcome_is_shown_only_once() {
    let mut settings = SettingsFile::default();
    assert!(mark_chatgpt_welcome(&mut settings));
    assert!(!mark_chatgpt_welcome(&mut settings));
}

#[test]
fn format_byok_error_strips_internal_prefixes() {
    assert_eq!(
        format_byok_error("MUMO_CHATGPT_USAGE_LIMIT:上限に達しました"),
        "上限に達しました"
    );
    assert_eq!(
        format_byok_error("MUMO_OAUTH_REAUTH:再認証が必要です"),
        "再認証が必要です"
    );
    assert_eq!(format_byok_error("plain error"), "plain error");
}

#[test]
fn provider_status_distinguishes_oauth_reauth_from_not_connected() {
    let mut provider = ProviderFile::new(
        "chatgpt-oauth".into(),
        "ChatGPT".into(),
        "openai".into(),
        OPENAI_OFFICIAL_BASE_URL.into(),
    );
    let mut transport = mumo_core::byok::types::ProviderTransport::from_file(&provider).unwrap();
    transport.auth_mode = AuthMode::OAuth;
    transport.write_to(&mut provider);

    let mut state = ProvidersState::new();
    state.oauth_connected.insert("chatgpt-oauth".into(), false);
    state.oauth_reauth.insert("chatgpt-oauth".into(), true);
    let (reauth_text, _) = provider_status(&provider, &state);
    assert_eq!(
        reauth_text,
        ui_text!("settings.providers.provider_status.oauth_reauth_required")
    );

    state.oauth_reauth.insert("chatgpt-oauth".into(), false);
    let (not_signed_text, _) = provider_status(&provider, &state);
    assert_eq!(
        not_signed_text,
        ui_text!("settings.providers.provider_status.oauth_required")
    );
}
