use serde::{Deserialize, Serialize};

pub use super::transport::ProviderTransport;

pub const CHATGPT_USAGE_SETTINGS_URL: &str = "https://chatgpt.com/settings/usage";
pub const OPENAI_OFFICIAL_BASE_URL: &str = "https://api.openai.com/v1";

pub(crate) const EMPTY_RESPONSE: &str =
    "HARNESS_EMPTY_RESPONSE:応答テキストが見つかりませんでした。";

pub(crate) const ERROR_PREFIX_OAUTH_REAUTH: &str = "MUMO_OAUTH_REAUTH:";
pub(crate) const ERROR_PREFIX_CHATGPT_USAGE_LIMIT: &str = "MUMO_CHATGPT_USAGE_LIMIT:";
pub(crate) const ERROR_PREFIX_CHATGPT_USAGE_UNAVAILABLE: &str = "MUMO_CHATGPT_USAGE_UNAVAILABLE:";
pub(crate) const ERROR_PREFIX_CHATGPT_NOT_ELIGIBLE: &str = "MUMO_CHATGPT_NOT_ELIGIBLE:";
pub(crate) const ERROR_PREFIX_OAUTH_SAVE_FAILED: &str = "MUMO_OAUTH_SAVE_FAILED:";
pub(crate) const ERROR_PREFIX_API_KEY_REJECTED: &str = "MUMO_API_KEY_REJECTED:";
pub(crate) const ERROR_PREFIX_MODEL_FETCH_FAILED: &str = "MUMO_MODEL_FETCH_FAILED:";
pub(crate) const ERROR_PREFIX_STREAM_INTERRUPTED: &str = "MUMO_STREAM_INTERRUPTED:";

/// Machine-readable error classification extracted from BYOK / OAuth error strings so UI layers can
/// show targeted recovery actions without fragile string matching.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByokErrorKind {
    OAuthReauthRequired,
    ChatGptUsageLimitReached,
    ChatGptUsageUnavailable,
    ChatGptNotEligible,
    OAuthSaveFailed,
    ApiKeyRejected,
    ModelFetchFailed,
    StreamInterrupted,
    Other,
}

impl ByokErrorKind {
    pub fn classify(message: &str) -> Self {
        let trimmed = message.trim();
        if trimmed.starts_with(ERROR_PREFIX_OAUTH_REAUTH) {
            Self::OAuthReauthRequired
        } else if trimmed.starts_with(ERROR_PREFIX_CHATGPT_USAGE_LIMIT)
            || trimmed.contains("subscription_sharing_usage_limit_exceeded")
        {
            Self::ChatGptUsageLimitReached
        } else if trimmed.starts_with(ERROR_PREFIX_CHATGPT_USAGE_UNAVAILABLE)
            || trimmed.contains("subscription_sharing_usage_unavailable")
            || trimmed.contains("subscription_sharing_user_unavailable")
        {
            Self::ChatGptUsageUnavailable
        } else if trimmed.starts_with(ERROR_PREFIX_CHATGPT_NOT_ELIGIBLE)
            || trimmed.contains("subscription_sharing_user_not_eligible")
        {
            Self::ChatGptNotEligible
        } else if trimmed.starts_with(ERROR_PREFIX_OAUTH_SAVE_FAILED) {
            Self::OAuthSaveFailed
        } else if trimmed.starts_with(ERROR_PREFIX_API_KEY_REJECTED) {
            Self::ApiKeyRejected
        } else if trimmed.starts_with(ERROR_PREFIX_MODEL_FETCH_FAILED) {
            Self::ModelFetchFailed
        } else if trimmed.contains(ERROR_PREFIX_STREAM_INTERRUPTED) {
            Self::StreamInterrupted
        } else {
            Self::Other
        }
    }

    pub fn strip_prefix(message: &str) -> &str {
        for prefix in [
            ERROR_PREFIX_OAUTH_REAUTH,
            ERROR_PREFIX_CHATGPT_USAGE_LIMIT,
            ERROR_PREFIX_CHATGPT_USAGE_UNAVAILABLE,
            ERROR_PREFIX_CHATGPT_NOT_ELIGIBLE,
            ERROR_PREFIX_OAUTH_SAVE_FAILED,
            ERROR_PREFIX_API_KEY_REJECTED,
            ERROR_PREFIX_MODEL_FETCH_FAILED,
            ERROR_PREFIX_STREAM_INTERRUPTED,
            "HARNESS_EMPTY_RESPONSE:",
            "HARNESS_SCOPE_BLOCKED:",
            "HARNESS_RESPONSE_BLOCKED:",
            "HARNESS_PARSE_ERROR:",
        ] {
            if let Some(rest) = message.strip_prefix(prefix) {
                return rest.trim();
            }
        }
        message
    }
}

pub(crate) fn tag_error(prefix: &str, message: impl AsRef<str>) -> String {
    let msg = message.as_ref();
    if msg.starts_with(prefix) {
        msg.to_string()
    } else {
        format!("{prefix}{msg}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Openai,
    Anthropic,
    AnthropicCompat,
    Gemini,
    Groq,
    Xai,
    OpenaiCompat,
    Ollama,
    ManagedLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    #[default]
    Default,
    Bearer,
    XApiKey,
    ApiKey,
    CustomHeader,
    #[serde(rename = "oauth")]
    OAuth,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NameValuePair {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchModelsInput {
    pub provider_id: String,
    pub kind: ProviderKind,
    pub base_url: String,
    #[serde(default)]
    pub api_key_override: Option<String>,
    #[serde(default)]
    pub auth_mode: AuthMode,
    #[serde(default)]
    pub auth_header_name: Option<String>,
    #[serde(default)]
    pub auth_header_prefix: Option<String>,
    #[serde(default)]
    pub custom_headers: Vec<NameValuePair>,
    #[serde(default)]
    pub query_params: Vec<NameValuePair>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredModel {
    pub id: String,
    pub name: String,
    pub capabilities: Vec<String>,
    pub recommended_for: Vec<String>,
    pub translation_only: bool,
    pub context_window: Option<u64>,
    pub modalities: ModelModalities,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ModelModalities {
    pub input: Vec<String>,
    pub output: Vec<String>,
    pub text_chat: bool,
    pub speech_synthesis: bool,
    /// Whether the Gemini catalog explicitly advertises generateContent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation_supported: Option<bool>,
    /// No input or output modalities are known: shown, but off until the user turns it on.
    pub unverified: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lifecycle: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchModelsResult {
    pub models: Vec<DiscoveredModel>,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub model_count: usize,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderTarget {
    pub provider_id: String,
    pub kind: ProviderKind,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub auth_mode: AuthMode,
    #[serde(default)]
    pub auth_header_name: Option<String>,
    #[serde(default)]
    pub auth_header_prefix: Option<String>,
    #[serde(default)]
    pub custom_headers: Vec<NameValuePair>,
    #[serde(default)]
    pub query_params: Vec<NameValuePair>,
    /// The model only translates (PLaMo translate, TranslateGemma): it cannot follow JSON, style or routing prompts.
    #[serde(default)]
    pub translation_only: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteInput {
    pub provider_id: String,
    pub kind: ProviderKind,
    pub base_url: String,
    pub model: String,
    pub system_prompt: String,
    pub user_prompt: String,
    #[serde(default)]
    pub temperature: Option<f32>,
    #[serde(default)]
    pub auth_mode: AuthMode,
    #[serde(default)]
    pub auth_header_name: Option<String>,
    #[serde(default)]
    pub auth_header_prefix: Option<String>,
    #[serde(default)]
    pub custom_headers: Vec<NameValuePair>,
    #[serde(default)]
    pub query_params: Vec<NameValuePair>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteResult {
    pub text: String,
    pub model: String,
}
