use std::collections::HashSet;

use reqwest::{RequestBuilder, Response, StatusCode};
use serde::{Deserialize, de::DeserializeOwned};

use super::{http, speech_api::compatible_voices};
#[cfg(any(windows, test))]
use crate::tts::Request;
use crate::tts::engine::{ApiKeyRule, Catalog, EngineSettings, EngineSpec, ModelChoice, preset};
use crate::tts::{Connection, TtsModel, Voice};

const ANIWAFFLE_URL: &str = "https://aniwaffle.com/v1";

pub(in crate::tts) const SPEC: EngineSpec = EngineSpec {
    voices: Catalog::Remote(|connection, key| {
        Box::pin(async move { Aniwaffle::new(connection, key)?.voices().await })
    }),
    models: Catalog::Remote(|connection, key| {
        Box::pin(async move { Aniwaffle::new(connection, key)?.models().await })
    }),
    #[cfg(any(windows, test))]
    synthesize: Some(|request, key| {
        Box::pin(async move {
            Aniwaffle::new(&request.connection, key)?
                .synthesize(request)
                .await
        })
    }),
    ..EngineSpec::new(EngineSettings {
        api_key: Some(ApiKeyRule {
            required: true,
            missing_message: None,
        }),
        model_choice: ModelChoice::Optional,
        manual_voice_fallback: true,
        languages: &["ja", "en"],
        ..EngineSettings::new(
            "Aniwaffle",
            &[preset("Aniwaffle", Some(ANIWAFFLE_URL), None)],
        )
    })
};

// Stable codes let both settings and playback localize errors without exposing server details.
pub const ANIWAFFLE_CREDIT_ERROR: &str = "tts.aniwaffle.insufficient_credit";
pub const ANIWAFFLE_LENGTH_ERROR: &str = "tts.aniwaffle.text_too_long";
pub const ANIWAFFLE_KEY_ERROR: &str = "tts.aniwaffle.invalid_key";
pub const ANIWAFFLE_ENDPOINT_ERROR: &str = "tts.aniwaffle.invalid_endpoint";

#[derive(Deserialize)]
struct ModelCatalog {
    models: Vec<TtsModel>,
}

pub(super) struct Aniwaffle<'a> {
    base: &'a str,
    key: &'a str,
}

impl<'a> Aniwaffle<'a> {
    pub(super) fn new(connection: &Connection, key: Option<&'a str>) -> Result<Self, String> {
        // Never route a workspace key to a URL supplied by imported settings.
        if connection
            .url
            .as_deref()
            .is_some_and(|url| url.trim().trim_end_matches('/') != ANIWAFFLE_URL)
        {
            return Err(ANIWAFFLE_ENDPOINT_ERROR.into());
        }
        let key = key
            .map(str::trim)
            .filter(|key| {
                !key.is_empty() && key.len() <= 4096 && key.bytes().all(|b| b.is_ascii_graphic())
            })
            .ok_or(ANIWAFFLE_KEY_ERROR)?;
        Ok(Self {
            base: ANIWAFFLE_URL,
            key,
        })
    }

    async fn checked(request: RequestBuilder) -> Result<Response, String> {
        let response = request.send().await.map_err(http::network_error)?;
        if response.status() == StatusCode::PAYMENT_REQUIRED {
            // Before the first top-up, a request over 500 characters also returns 402.
            return Err(ANIWAFFLE_CREDIT_ERROR.into());
        }
        http::check_status(response)
    }

    async fn catalog<T: DeserializeOwned>(&self, resource: &str) -> Result<T, String> {
        let url = http::endpoint_from(self.base, &[resource])?;
        let get = http::client(&url, http::LIST_TIMEOUT)?
            .get(url)
            .bearer_auth(self.key);
        http::json_body(Self::checked(get).await?, http::JSON_LIMIT).await
    }

    pub(super) async fn models(&self) -> Result<Vec<TtsModel>, String> {
        let ModelCatalog { mut models } = self.catalog("models").await?;
        let mut seen = HashSet::new();
        models.retain(|model| {
            // /audio/speech silently substitutes Mono for a non-Waffle ID.
            model
                .id
                .strip_prefix("waffle:")
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_graphic()))
                && !model.name.trim().is_empty()
                && !model.name.chars().any(char::is_control)
                && seen.insert(model.id.clone())
        });
        Ok(models)
    }

    pub(super) async fn voices(&self) -> Result<Vec<Voice>, String> {
        compatible_voices(&self.catalog("voices").await?)
    }

    #[cfg(any(windows, test))]
    pub(super) async fn synthesize(&self, request: &Request) -> Result<(Vec<u8>, f32), String> {
        if request.text.chars().count() > 20_000 {
            return Err(ANIWAFFLE_LENGTH_ERROR.into());
        }
        let url = http::endpoint_from(self.base, &["audio", "speech"])?;
        let model = request
            .connection
            .model
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty());
        // Aniwaffle ignores speed. Apply it once in the local WAV player.
        let post = super::speech_api::speech_post(url, Some(self.key), request, model, None)?;
        let bytes = http::bounded(Self::checked(post).await?, http::AUDIO_LIMIT).await?;
        Ok((bytes, request.rate))
    }
}

#[cfg(test)]
mod tests;
