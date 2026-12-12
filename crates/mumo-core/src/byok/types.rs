use serde::{Deserialize, Serialize};

pub(crate) const EMPTY_RESPONSE: &str =
    "HARNESS_EMPTY_RESPONSE:応答テキストが見つかりませんでした。";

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
