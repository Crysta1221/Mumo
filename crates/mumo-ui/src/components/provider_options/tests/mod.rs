use super::*;

#[test]
fn key_requirements_follow_the_auth_scheme() {
    for kind in [
        ProviderKind::Gemini,
        ProviderKind::OpenaiCompat,
        ProviderKind::AnthropicCompat,
        ProviderKind::Ollama,
    ] {
        assert!(!requires_api_key(kind, AuthMode::None));
        assert!(!requires_api_key(kind, AuthMode::OAuth));
        assert!(requires_api_key(kind, AuthMode::CustomHeader));
    }
    assert!(requires_api_key(ProviderKind::Gemini, AuthMode::Default));
    assert!(requires_api_key(ProviderKind::Anthropic, AuthMode::Default));
    assert!(!requires_api_key(
        ProviderKind::AnthropicCompat,
        AuthMode::Default
    ));
    assert!(!requires_api_key(ProviderKind::Ollama, AuthMode::Default));
    assert!(!requires_api_key(
        ProviderKind::OpenaiCompat,
        AuthMode::Default
    ));
}
