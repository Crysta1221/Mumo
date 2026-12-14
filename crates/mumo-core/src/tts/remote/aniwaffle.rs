use reqwest::{RequestBuilder, Response, StatusCode};

use super::{compatible_voices, http};
#[cfg(any(windows, test))]
use crate::tts::Request;
use crate::tts::engine::ANIWAFFLE_URL;
use crate::tts::{Connection, Voice};

// Stable codes let both settings and playback localize errors without exposing server details.
pub const ANIWAFFLE_CREDIT_ERROR: &str = "tts.aniwaffle.insufficient_credit";
pub const ANIWAFFLE_LENGTH_ERROR: &str = "tts.aniwaffle.text_too_long";
pub const ANIWAFFLE_KEY_ERROR: &str = "tts.aniwaffle.invalid_key";
pub const ANIWAFFLE_ENDPOINT_ERROR: &str = "tts.aniwaffle.invalid_endpoint";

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

    pub(super) async fn voices(&self) -> Result<Vec<Voice>, String> {
        let url = http::endpoint_from(self.base, &["voices"])?;
        let get = http::client(&url, http::LIST_TIMEOUT)?
            .get(url)
            .bearer_auth(self.key);
        let catalog = http::json_body(Self::checked(get).await?, http::JSON_LIMIT).await?;
        compatible_voices(&catalog)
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
        let post = super::speech_post(url, Some(self.key), request, model, None)?;
        let bytes = http::bounded(Self::checked(post).await?, http::AUDIO_LIMIT).await?;
        Ok((bytes, request.rate))
    }
}

#[cfg(test)]
mod tests;
