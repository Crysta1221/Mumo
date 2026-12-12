//! The providers BYOK can talk to.
//!
//! Eight kinds share four wire protocols, so the code is one module per protocol: `openai` (OpenAI, Groq, xAI and
//! OpenAI-compatible gateways), `anthropic` (Anthropic and Anthropic-compatible gateways), `gemini` and `ollama`. Each
//! module knows how to complete, stream and list models for its protocol. This file is the one place that maps a
//! kind to a protocol: every `match` here is exhaustive, so a new `ProviderKind` does not compile until it is
//! registered in each of them.

mod anthropic;
mod gemini;
mod ollama;
mod openai;

use reqwest::Client;
use reqwest::header::HeaderMap;
use serde_json::Value;

use super::completion::PreparedTarget;
use super::stream::StreamAttempt;
use super::types::{CompleteResult, ProviderKind};

pub(in crate::byok) struct RawModelItem {
    pub(in crate::byok) id: String,
    pub(in crate::byok) name: Option<String>,
    pub(in crate::byok) context_window: Option<u64>,
    pub(in crate::byok) metadata: Value,
}

/// Where a kind points when the user leaves the base URL empty. `None` means the user has to give one.
pub(super) fn default_base_url(kind: ProviderKind) -> Option<&'static str> {
    match kind {
        ProviderKind::Openai => Some("https://api.openai.com/v1"),
        ProviderKind::Anthropic => Some("https://api.anthropic.com/v1"),
        ProviderKind::Gemini => Some("https://generativelanguage.googleapis.com/v1beta"),
        ProviderKind::Groq => Some("https://api.groq.com/openai/v1"),
        ProviderKind::Xai => Some("https://api.x.ai/v1"),
        ProviderKind::Ollama => Some("http://localhost:11434"),
        ProviderKind::OpenaiCompat | ProviderKind::AnthropicCompat | ProviderKind::ManagedLocal => {
            None
        }
    }
}

/// A header the protocol itself needs on every request.
pub(super) fn protocol_header(kind: ProviderKind) -> Option<(&'static str, &'static str)> {
    match kind {
        ProviderKind::Anthropic => Some(("anthropic-version", anthropic::ANTHROPIC_VERSION)),
        ProviderKind::AnthropicCompat => {
            Some(("anthropic-version", anthropic::ANTHROPIC_COMPAT_VERSION))
        }
        ProviderKind::Openai
        | ProviderKind::Groq
        | ProviderKind::Xai
        | ProviderKind::OpenaiCompat
        | ProviderKind::Gemini
        | ProviderKind::Ollama
        | ProviderKind::ManagedLocal => None,
    }
}

/// The header that carries the key when the auth mode is the protocol default.
pub(super) fn default_auth_header(kind: ProviderKind, key: &str) -> (&'static str, String) {
    match kind {
        ProviderKind::Gemini => ("x-goog-api-key", key.to_string()),
        // The key goes in `Authorization: Bearer`; `x-api-key` is the legacy Anthropic header, still accepted.
        ProviderKind::Anthropic
        | ProviderKind::Openai
        | ProviderKind::AnthropicCompat
        | ProviderKind::Groq
        | ProviderKind::Xai
        | ProviderKind::OpenaiCompat
        | ProviderKind::Ollama
        | ProviderKind::ManagedLocal => ("Authorization", format!("Bearer {key}")),
    }
}

/// Whether a provider of this kind connects without a key when the auth mode is the protocol default.
pub(super) fn key_optional(kind: ProviderKind) -> bool {
    match kind {
        ProviderKind::Ollama
        | ProviderKind::OpenaiCompat
        | ProviderKind::AnthropicCompat
        | ProviderKind::ManagedLocal => true,
        ProviderKind::Openai
        | ProviderKind::Anthropic
        | ProviderKind::Gemini
        | ProviderKind::Groq
        | ProviderKind::Xai => false,
    }
}

/// The latest Anthropic API version removes `temperature`: a request that sends one is a 400.
pub(super) fn drops_temperature(kind: ProviderKind) -> bool {
    kind == ProviderKind::Anthropic
}

/// The key of the bundled model catalog for an official endpoint of this kind, if `host` is that endpoint.
pub(super) fn catalog_provider(kind: ProviderKind, host: &str) -> Option<&'static str> {
    match (kind, host) {
        (ProviderKind::Gemini, "generativelanguage.googleapis.com") => Some("gemini"),
        (ProviderKind::Openai, "api.openai.com") => Some("openai"),
        (ProviderKind::Anthropic, "api.anthropic.com") => Some("anthropic"),
        (ProviderKind::Groq, "api.groq.com") => Some("groq"),
        (ProviderKind::Xai, "api.x.ai") => Some("xai"),
        _ => None,
    }
}

pub(super) async fn complete(
    target: &PreparedTarget,
    client: &Client,
    system_prompt: &str,
    user_prompt: &str,
    temperature: Option<f32>,
) -> Result<CompleteResult, String> {
    match target.kind {
        ProviderKind::Openai
        | ProviderKind::Groq
        | ProviderKind::Xai
        | ProviderKind::OpenaiCompat
        | ProviderKind::ManagedLocal => {
            openai::complete(target, client, system_prompt, user_prompt, temperature).await
        }
        ProviderKind::Anthropic | ProviderKind::AnthropicCompat => {
            anthropic::complete(target, client, system_prompt, user_prompt, temperature).await
        }
        ProviderKind::Gemini => {
            gemini::complete(target, client, system_prompt, user_prompt, temperature).await
        }
        ProviderKind::Ollama => {
            ollama::complete(target, client, system_prompt, user_prompt, temperature).await
        }
    }
}

/// The requests to try, in order, to stream an answer.
pub(super) fn stream_attempts(
    target: &PreparedTarget,
    system_prompt: &str,
    user_prompt: &str,
    temperature: Option<f32>,
) -> Vec<StreamAttempt> {
    match target.kind {
        ProviderKind::Openai
        | ProviderKind::Groq
        | ProviderKind::Xai
        | ProviderKind::OpenaiCompat
        | ProviderKind::ManagedLocal => {
            openai::stream_attempts(target, system_prompt, user_prompt, temperature)
        }
        ProviderKind::Anthropic | ProviderKind::AnthropicCompat => {
            anthropic::stream_attempts(target, system_prompt, user_prompt, temperature)
        }
        ProviderKind::Gemini => {
            gemini::stream_attempts(target, system_prompt, user_prompt, temperature)
        }
        ProviderKind::Ollama => {
            ollama::stream_attempts(target, system_prompt, user_prompt, temperature)
        }
    }
}

/// Asks the provider which models it offers.
pub(super) async fn list_models(
    kind: ProviderKind,
    client: &Client,
    base_url: &str,
    headers: &HeaderMap,
    query: &[(String, String)],
) -> Result<Vec<RawModelItem>, String> {
    match kind {
        ProviderKind::Openai
        | ProviderKind::Groq
        | ProviderKind::Xai
        | ProviderKind::OpenaiCompat => {
            openai::list_models(kind, client, base_url, headers, query).await
        }
        ProviderKind::Anthropic | ProviderKind::AnthropicCompat => {
            anthropic::list_models(kind, client, base_url, headers, query).await
        }
        ProviderKind::Gemini => gemini::list_models(client, base_url, headers, query).await,
        ProviderKind::Ollama => ollama::list_models(client, base_url, headers, query).await,
        ProviderKind::ManagedLocal => {
            Err("ローカルモデルはMumoの設定から管理してください。".into())
        }
    }
}
