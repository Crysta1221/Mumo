//! Shared, credential-free provider settings for model discovery and generation.

use serde::Deserialize;

use crate::storage::ProviderFile;

use super::http::{build_query_pairs_for_auth, build_request_headers, resolve_base_url};
use super::keys::resolve_auth_secret;

use super::types::{AuthMode, FetchModelsInput, NameValuePair, ProviderKind, ProviderTarget};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderTransport {
    pub provider_id: String,
    pub kind: ProviderKind,
    pub base_url: String,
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

impl ProviderTransport {
    pub fn new(provider_id: String, kind: ProviderKind, base_url: String) -> Self {
        Self {
            provider_id,
            kind,
            base_url,
            auth_mode: AuthMode::Default,
            auth_header_name: None,
            auth_header_prefix: None,
            custom_headers: Vec::new(),
            query_params: Vec::new(),
        }
    }

    pub fn has_valid_base_url(&self) -> bool {
        !self.base_url.trim().is_empty()
            && super::http::normalize_base_url(self.kind, &self.base_url)
                .is_ok_and(|url| reqwest::Url::parse(&url).is_ok_and(|url| url.host().is_some()))
    }

    /// Legacy files use both null and missing fields. Reject malformed non-null
    /// settings rather than silently changing the requested authentication mode.
    pub fn from_file(file: &ProviderFile) -> Option<Self> {
        file.transport()
    }

    /// Update only the transport fields. Credentials stay in the OS keyring.
    pub fn write_to(&self, file: &mut ProviderFile) {
        file.write_transport(self);
    }

    pub fn target(self, model: String, translation_only: bool) -> ProviderTarget {
        ProviderTarget {
            provider_id: self.provider_id,
            kind: self.kind,
            base_url: self.base_url,
            model,
            auth_mode: self.auth_mode,
            auth_header_name: self.auth_header_name,
            auth_header_prefix: self.auth_header_prefix,
            custom_headers: self.custom_headers,
            query_params: self.query_params,
            translation_only,
        }
    }

    pub fn fetch_models_input(self, api_key_override: Option<String>) -> FetchModelsInput {
        FetchModelsInput {
            provider_id: self.provider_id,
            kind: self.kind,
            base_url: self.base_url,
            api_key_override,
            auth_mode: self.auth_mode,
            auth_header_name: self.auth_header_name,
            auth_header_prefix: self.auth_header_prefix,
            custom_headers: self.custom_headers,
            query_params: self.query_params,
        }
    }
}

pub(super) struct ResolvedTransport {
    pub base_url: String,
    pub headers: reqwest::header::HeaderMap,
    pub query: Vec<(String, String)>,
}

impl ProviderTransport {
    pub(super) async fn resolve(
        &self,
        api_key_override: Option<&str>,
    ) -> Result<ResolvedTransport, String> {
        let key = resolve_auth_secret(
            &self.provider_id,
            self.kind,
            self.auth_mode,
            api_key_override,
        )
        .await?;
        Ok(ResolvedTransport {
            base_url: resolve_base_url(self.kind, self.auth_mode, &self.base_url)?,
            headers: build_request_headers(
                self.kind,
                self.auth_mode,
                self.auth_header_name.as_deref(),
                self.auth_header_prefix.as_deref(),
                key.as_deref(),
                &self.custom_headers,
            )?,
            query: build_query_pairs_for_auth(self.auth_mode, &self.query_params),
        })
    }
}

// Preserve flat Rust struct literals and the existing wire format at the API boundary.
impl From<&ProviderTarget> for ProviderTransport {
    fn from(target: &ProviderTarget) -> Self {
        Self {
            provider_id: target.provider_id.clone(),
            kind: target.kind,
            base_url: target.base_url.clone(),
            auth_mode: target.auth_mode,
            auth_header_name: target.auth_header_name.clone(),
            auth_header_prefix: target.auth_header_prefix.clone(),
            custom_headers: target.custom_headers.clone(),
            query_params: target.query_params.clone(),
        }
    }
}

impl FetchModelsInput {
    pub(super) fn split(self) -> (ProviderTransport, Option<String>) {
        (
            ProviderTransport {
                provider_id: self.provider_id,
                kind: self.kind,
                base_url: self.base_url,
                auth_mode: self.auth_mode,
                auth_header_name: self.auth_header_name,
                auth_header_prefix: self.auth_header_prefix,
                custom_headers: self.custom_headers,
                query_params: self.query_params,
            },
            self.api_key_override,
        )
    }
}

#[cfg(test)]
mod tests;
