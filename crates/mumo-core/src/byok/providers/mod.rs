//! The providers BYOK can talk to.
//!
//! Nine kinds share four wire protocols, so the code is one module per protocol: `openai` (OpenAI, Groq, xAI,
//! OpenAI-compatible gateways and managed local), `anthropic` (Anthropic and Anthropic-compatible gateways), `gemini`
//! and `ollama`. Each module knows how to complete, stream and list models for its protocol. This file is the one
//! place that maps a kind to a protocol and its static specification: every `match` here is exhaustive, so a new
//! `ProviderKind` does not compile until it is registered in each of them.

mod anthropic;
mod gemini;
mod generation;
mod ollama;
mod openai;
mod openai_responses;

pub(super) use generation::{Prompt, Protocol};

use serde_json::Value;

use super::http::ProviderClient;
use super::types::ProviderKind;

/// Static capability and protocol metadata for a [`ProviderKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderSpec {
    /// Default base URL when the user leaves it empty, or `""` when the user must provide one.
    pub default_base_url: &'static str,
    /// Protocol-required header sent on every request, if any.
    pub protocol_header: Option<(&'static str, &'static str)>,
    /// Default `(header_name, value_prefix)` used when `AuthMode::Default` sends an API key.
    pub default_auth_header: (&'static str, &'static str),
    /// Whether this provider can connect without an API key under `AuthMode::Default`.
    pub key_optional: bool,
    /// Whether the provider's API rejects `temperature` (e.g. latest Anthropic API version).
    pub drops_temperature: bool,
    /// Whether this provider accepts PDF attachments.
    pub supports_pdf: bool,
    /// Whether this provider runs locally on the user's machine.
    pub is_local: bool,
    /// Bundled model catalog provider key when targeting the official endpoint, if any.
    pub catalog_provider: Option<&'static str>,
}

const OPENAI_SPEC: ProviderSpec = ProviderSpec {
    default_base_url: "https://api.openai.com/v1",
    protocol_header: None,
    default_auth_header: ("Authorization", "Bearer "),
    key_optional: false,
    drops_temperature: false,
    supports_pdf: true,
    is_local: false,
    catalog_provider: Some("openai"),
};

const ANTHROPIC_SPEC: ProviderSpec = ProviderSpec {
    default_base_url: "https://api.anthropic.com/v1",
    protocol_header: Some(("anthropic-version", anthropic::ANTHROPIC_VERSION)),
    // The key goes in `Authorization: Bearer`; `x-api-key` is the legacy Anthropic header, still accepted.
    default_auth_header: ("Authorization", "Bearer "),
    key_optional: false,
    drops_temperature: true,
    supports_pdf: true,
    is_local: false,
    catalog_provider: Some("anthropic"),
};

const ANTHROPIC_COMPAT_SPEC: ProviderSpec = ProviderSpec {
    default_base_url: "",
    protocol_header: Some(("anthropic-version", anthropic::ANTHROPIC_COMPAT_VERSION)),
    default_auth_header: ("Authorization", "Bearer "),
    key_optional: true,
    drops_temperature: false,
    supports_pdf: true,
    is_local: false,
    catalog_provider: None,
};

const GEMINI_SPEC: ProviderSpec = ProviderSpec {
    default_base_url: "https://generativelanguage.googleapis.com/v1beta",
    protocol_header: None,
    default_auth_header: ("x-goog-api-key", ""),
    key_optional: false,
    drops_temperature: false,
    supports_pdf: true,
    is_local: false,
    catalog_provider: Some("gemini"),
};

const GROQ_SPEC: ProviderSpec = ProviderSpec {
    default_base_url: "https://api.groq.com/openai/v1",
    protocol_header: None,
    default_auth_header: ("Authorization", "Bearer "),
    key_optional: false,
    drops_temperature: false,
    supports_pdf: false,
    is_local: false,
    catalog_provider: Some("groq"),
};

const XAI_SPEC: ProviderSpec = ProviderSpec {
    default_base_url: "https://api.x.ai/v1",
    protocol_header: None,
    default_auth_header: ("Authorization", "Bearer "),
    key_optional: false,
    drops_temperature: false,
    supports_pdf: false,
    is_local: false,
    catalog_provider: Some("xai"),
};

const OPENAI_COMPAT_SPEC: ProviderSpec = ProviderSpec {
    default_base_url: "",
    protocol_header: None,
    default_auth_header: ("Authorization", "Bearer "),
    key_optional: true,
    drops_temperature: false,
    supports_pdf: true,
    is_local: false,
    catalog_provider: None,
};

const OLLAMA_SPEC: ProviderSpec = ProviderSpec {
    default_base_url: "http://localhost:11434",
    protocol_header: None,
    default_auth_header: ("Authorization", "Bearer "),
    key_optional: true,
    drops_temperature: false,
    supports_pdf: false,
    is_local: true,
    catalog_provider: None,
};

const MANAGED_LOCAL_SPEC: ProviderSpec = ProviderSpec {
    default_base_url: "",
    protocol_header: None,
    default_auth_header: ("Authorization", "Bearer "),
    key_optional: true,
    drops_temperature: false,
    supports_pdf: false,
    is_local: true,
    catalog_provider: None,
};

impl ProviderKind {
    /// Stable identifier used in provider files and model references.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Openai => "openai",
            Self::Anthropic => "anthropic",
            Self::AnthropicCompat => "anthropic_compat",
            Self::Gemini => "gemini",
            Self::Groq => "groq",
            Self::Xai => "xai",
            Self::OpenaiCompat => "openai_compat",
            Self::Ollama => "ollama",
            Self::ManagedLocal => "managed_local",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        use serde::Deserialize;
        Self::deserialize(serde::de::value::StrDeserializer::<serde::de::value::Error>::new(id))
            .ok()
    }

    /// Returns the static specification for this provider kind.
    pub const fn spec(self) -> &'static ProviderSpec {
        match self {
            Self::Openai => &OPENAI_SPEC,
            Self::Anthropic => &ANTHROPIC_SPEC,
            Self::AnthropicCompat => &ANTHROPIC_COMPAT_SPEC,
            Self::Gemini => &GEMINI_SPEC,
            Self::Groq => &GROQ_SPEC,
            Self::Xai => &XAI_SPEC,
            Self::OpenaiCompat => &OPENAI_COMPAT_SPEC,
            Self::Ollama => &OLLAMA_SPEC,
            Self::ManagedLocal => &MANAGED_LOCAL_SPEC,
        }
    }
}

pub(in crate::byok) struct RawModelItem {
    pub(in crate::byok) id: String,
    pub(in crate::byok) name: Option<String>,
    pub(in crate::byok) context_window: Option<u64>,
    pub(in crate::byok) metadata: Value,
}

/// Where a kind points when the user leaves the base URL empty. `None` means the user has to give one.
pub(super) fn default_base_url(kind: ProviderKind) -> Option<&'static str> {
    let url = kind.spec().default_base_url;
    (!url.is_empty()).then_some(url)
}

/// A header the protocol itself needs on every request.
pub(super) fn protocol_header(kind: ProviderKind) -> Option<(&'static str, &'static str)> {
    kind.spec().protocol_header
}

/// The header that carries the key when the auth mode is the protocol default.
pub(super) fn default_auth_header(kind: ProviderKind, key: &str) -> (&'static str, String) {
    let (name, prefix) = kind.spec().default_auth_header;
    (name, format!("{prefix}{key}"))
}

/// Whether a provider of this kind connects without a key when the auth mode is the protocol default.
pub(super) fn key_optional(kind: ProviderKind) -> bool {
    kind.spec().key_optional
}

/// The latest Anthropic API version removes `temperature`: a request that sends one is a 400.
pub(super) fn drops_temperature(kind: ProviderKind) -> bool {
    kind.spec().drops_temperature
}

/// The key of the bundled model catalog for an official endpoint of this kind, if `host` is that endpoint.
pub(super) fn catalog_provider(kind: ProviderKind, host: &str) -> Option<&'static str> {
    let spec = kind.spec();
    let provider = spec.catalog_provider?;
    let official_host = spec
        .default_base_url
        .strip_prefix("https://")
        .and_then(|rest| rest.split('/').next())?;
    (host == official_host).then_some(provider)
}

/// Asks the provider which models it offers.
pub(super) async fn list_models(
    kind: ProviderKind,
    client: ProviderClient<'_>,
    base_url: &str,
) -> Result<Vec<RawModelItem>, String> {
    match kind {
        ProviderKind::Openai
        | ProviderKind::Groq
        | ProviderKind::Xai
        | ProviderKind::OpenaiCompat => openai::list_models(kind, client, base_url).await,
        ProviderKind::Anthropic | ProviderKind::AnthropicCompat => {
            anthropic::list_models(kind, client, base_url).await
        }
        ProviderKind::Gemini => gemini::list_models(client, base_url).await,
        ProviderKind::Ollama => ollama::list_models(client, base_url).await,
        ProviderKind::ManagedLocal => {
            Err("ローカルモデルはMumoの設定から管理してください。".into())
        }
    }
}
