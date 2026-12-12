use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::paths::AppPaths;
use reqwest::Client;
use reqwest::header::HeaderMap;

use super::http::{
    build_client, build_query_pairs_for_auth, build_request_headers, resolve_base_url,
};
use super::keys::resolve_auth_secret;
use super::managed_local::{self, Profile, Server};
use super::providers;
use super::types::{AuthMode, CompleteInput, CompleteResult, ProviderKind, ProviderTarget};

const COMPLETION_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone)]
pub(crate) struct PreparedTarget {
    pub(crate) provider_id: String,
    pub(crate) model: String,
    pub(crate) translation_only: bool,
    pub(super) kind: ProviderKind,
    pub(super) auth_mode: AuthMode,
    pub(super) base_url: String,
    pub(super) headers: HeaderMap,
    pub(super) query: Vec<(String, String)>,
    pub(super) local_server: Option<std::sync::Arc<Server>>,
    pub(crate) local_profile: Option<Profile>,
}

impl PreparedTarget {
    #[cfg(test)]
    pub(crate) fn test_local(
        base_url: String,
        local_profile: Option<Profile>,
        translation_only: bool,
    ) -> Self {
        Self {
            provider_id: "mumo-local".into(),
            model: "plamo-3-translate-2b".into(),
            translation_only,
            kind: ProviderKind::ManagedLocal,
            auth_mode: AuthMode::Default,
            base_url,
            headers: HeaderMap::new(),
            query: Vec::new(),
            local_server: None,
            local_profile,
        }
    }

    pub(crate) fn is_local(&self) -> bool {
        self.local_profile.is_some() || super::http::is_local_url(&self.base_url)
    }

    pub(crate) fn capture_parallelism(&self) -> usize {
        if self.local_server.is_some() {
            self.local_profile.map_or(1, Profile::parallel_slots)
        } else if self.is_local() {
            1
        } else {
            3
        }
    }

    pub(crate) fn uses_plamo_ollama_template(&self) -> bool {
        self.kind == ProviderKind::Ollama
            && super::ollama_template::is_plamo_ollama_model(&self.model)
    }
}

static COMPLETION_CLIENT: OnceLock<Client> = OnceLock::new();

/// One client for the whole app: it keeps connections open between turns, so a turn skips the TCP and TLS handshake.
pub(crate) fn build_completion_client() -> Result<Client, String> {
    if let Some(client) = COMPLETION_CLIENT.get() {
        return Ok(client.clone());
    }
    let client = build_client(COMPLETION_TIMEOUT)?;
    Ok(COMPLETION_CLIENT.get_or_init(|| client).clone())
}

pub(crate) async fn prepare_target(
    paths: &AppPaths,
    target: &ProviderTarget,
) -> Result<PreparedTarget, String> {
    let model = target.model.trim();
    if model.is_empty() {
        return Err("モデルが指定されていません。".to_string());
    }
    if target.kind == ProviderKind::ManagedLocal {
        if target.provider_id != managed_local::PROVIDER_ID {
            return Err("ローカルモデルのプロバイダーを確認できません。".into());
        }
        let (server, profile) = managed_local::prepare(paths, model).await?;
        let mut headers = HeaderMap::new();
        let mut auth = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", server.key))
            .expect("UUID is a valid header");
        auth.set_sensitive(true);
        headers.insert(reqwest::header::AUTHORIZATION, auth);
        return Ok(PreparedTarget {
            provider_id: target.provider_id.clone(),
            model: model.into(),
            translation_only: profile.translation_only() || target.translation_only,
            kind: target.kind,
            auth_mode: target.auth_mode,
            base_url: server.url.clone(),
            headers,
            query: Vec::new(),
            local_server: Some(server),
            local_profile: Some(profile),
        });
    }
    let api_key =
        resolve_auth_secret(&target.provider_id, target.kind, target.auth_mode, None).await?;
    let base_url = resolve_base_url(target.kind, target.auth_mode, &target.base_url)?;
    let headers = build_request_headers(
        target.kind,
        target.auth_mode,
        target.auth_header_name.as_deref(),
        target.auth_header_prefix.as_deref(),
        api_key.as_deref(),
        &target.custom_headers,
    )?;
    let query = build_query_pairs_for_auth(target.auth_mode, &target.query_params);
    Ok(PreparedTarget {
        provider_id: target.provider_id.clone(),
        model: model.to_string(),
        translation_only: target.translation_only
            || (target.kind == ProviderKind::Ollama
                && super::ollama_template::is_plamo_ollama_model(model)),
        kind: target.kind,
        auth_mode: target.auth_mode,
        base_url,
        headers,
        query,
        local_server: None,
        local_profile: None,
    })
}

static NO_TEMPERATURE: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn no_temperature() -> &'static Mutex<HashSet<String>> {
    NO_TEMPERATURE.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Whether an error says the model refused the sampling temperature.
pub(super) fn refuses_temperature(message: &str) -> bool {
    message.to_ascii_lowercase().contains("temperature")
}

impl PreparedTarget {
    fn temperature_key(&self) -> String {
        format!("{}|{}", self.base_url, self.model)
    }

    /// Newer models accept only the default sampling: Anthropic's latest API version and ChatGPT
    /// OAuth (SIWC Responses API preview) drop the parameter outright, and OpenAI's reasoning
    /// models refuse it. A model that refused once is not asked again.
    pub(super) fn effective_temperature(&self, temperature: Option<f32>) -> Option<f32> {
        if self.auth_mode == AuthMode::OAuth || providers::drops_temperature(self.kind) {
            return None;
        }
        let refused = no_temperature()
            .lock()
            .map(|set| set.contains(&self.temperature_key()))
            .unwrap_or(false);
        if refused { None } else { temperature }
    }

    pub(super) fn remember_temperature_refused(&self) {
        if let Ok(mut set) = no_temperature().lock() {
            set.insert(self.temperature_key());
        }
    }

    pub(crate) async fn complete(
        &self,
        client: &Client,
        system_prompt: &str,
        user_prompt: &str,
        temperature: Option<f32>,
    ) -> Result<CompleteResult, String> {
        let client = self
            .local_server
            .as_ref()
            .map_or(client, |server| &server.client);
        let temperature = self.effective_temperature(temperature);
        match self
            .complete_once(client, system_prompt, user_prompt, temperature)
            .await
        {
            Err(message) if temperature.is_some() && refuses_temperature(&message) => {
                self.remember_temperature_refused();
                self.complete_once(client, system_prompt, user_prompt, None)
                    .await
            }
            result => result,
        }
    }

    async fn complete_once(
        &self,
        client: &Client,
        system_prompt: &str,
        user_prompt: &str,
        temperature: Option<f32>,
    ) -> Result<CompleteResult, String> {
        if self.auth_mode == AuthMode::OAuth {
            // ChatGPT OAuth plan usage requires streaming the Responses API with store=false.
            let mut sink = |_: &str| {};
            return self
                .stream(client, system_prompt, user_prompt, temperature, &mut sink)
                .await;
        }
        providers::complete(self, client, system_prompt, user_prompt, temperature).await
    }
}

pub async fn byok_complete(
    paths: &AppPaths,
    input: CompleteInput,
) -> Result<CompleteResult, String> {
    let target = ProviderTarget {
        provider_id: input.provider_id,
        kind: input.kind,
        base_url: input.base_url,
        model: input.model,
        auth_mode: input.auth_mode,
        auth_header_name: input.auth_header_name,
        auth_header_prefix: input.auth_header_prefix,
        custom_headers: input.custom_headers,
        query_params: input.query_params,
        translation_only: false,
    };
    let prepared = prepare_target(paths, &target).await?;
    let client = build_completion_client()?;
    prepared
        .complete(
            &client,
            &input.system_prompt,
            &input.user_prompt,
            input.temperature,
        )
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_parallelism_scales_remote_targets_only() {
        let local = PreparedTarget::test_local("http://127.0.0.1:11434/v1".into(), None, false);
        assert_eq!(local.capture_parallelism(), 1);

        let remote = PreparedTarget {
            provider_id: "openai".into(),
            kind: ProviderKind::Openai,
            base_url: "https://api.openai.com/v1".into(),
            ..local
        };
        assert_eq!(remote.capture_parallelism(), 3);
    }
}
