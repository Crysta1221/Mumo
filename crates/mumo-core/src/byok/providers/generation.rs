//! Shared endpoints and request lifecycle for both completion modes.

use reqwest::{Client, Response, StatusCode};
use serde_json::Value;

use super::{anthropic, gemini, ollama, openai, openai_responses};
use crate::byok::{
    AttachmentInput, PreparedTarget,
    http::{ProviderClient, read_json, send_request},
    stream::StreamItem,
    types::{AuthMode, CompleteResult, ERROR_PREFIX_STREAM_INTERRUPTED, ProviderKind},
};

pub(in crate::byok) struct Prompt<'a> {
    pub system: &'a str,
    pub user: &'a str,
    pub attachment: Option<&'a AttachmentInput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::byok) enum Protocol {
    OpenAi,
    OpenAiResponses,
    Anthropic,
    Gemini,
    Ollama,
}

pub(in crate::byok) struct Endpoint {
    pub url: String,
    pub protocol: Protocol,
}

impl Protocol {
    fn endpoint(self, url: String) -> Endpoint {
        Endpoint {
            url,
            protocol: self,
        }
    }

    pub(in crate::byok) fn body(
        self,
        target: &PreparedTarget,
        prompt: &Prompt<'_>,
        temperature: Option<f32>,
        stream: bool,
    ) -> Value {
        match self {
            Self::OpenAi => openai::body(target, prompt, temperature, stream),
            Self::OpenAiResponses => openai_responses::body(target, prompt),
            Self::Anthropic => anthropic::body(target, prompt, temperature, stream),
            Self::Gemini => gemini::body(prompt, temperature),
            Self::Ollama => ollama::body(target, prompt, temperature, stream),
        }
    }

    fn check_finish(self, value: &Value) -> Result<bool, String> {
        let reason = match self {
            Self::OpenAi => value.pointer("/choices/0/finish_reason"),
            Self::Gemini => value.pointer("/candidates/0/finishReason"),
            Self::Anthropic => value
                .pointer("/delta/stop_reason")
                .or_else(|| value.get("stop_reason")),
            Self::Ollama => value.get("done_reason"),
            Self::OpenAiResponses => return Ok(false),
        }
        .and_then(Value::as_str);
        if let Some(
            reason @ ("length"
            | "max_tokens"
            | "MAX_TOKENS"
            | "model_context_window_exceeded"
            | "content_filter"
            | "SAFETY"
            | "RECITATION"),
        ) = reason
        {
            return Err(format!(
                "{ERROR_PREFIX_STREAM_INTERRUPTED}応答が途中で終了しました ({reason})。"
            ));
        }
        Ok(match self {
            Self::OpenAi => reason == Some("stop"),
            Self::Gemini => reason == Some("STOP"),
            Self::Ollama => value["done"] == true,
            _ => false,
        })
    }

    pub(in crate::byok) fn stream_item(self, value: &Value) -> StreamItem {
        let terminal = match self.check_finish(value) {
            Ok(terminal) => terminal,
            Err(error) => return StreamItem::Error(error),
        };
        let item = match self {
            Self::OpenAi => openai::stream_item(value),
            Self::OpenAiResponses => openai_responses::stream_item(value),
            Self::Anthropic => anthropic::stream_item(value),
            Self::Gemini => gemini::stream_item(value),
            Self::Ollama => ollama::stream_item(value),
        };
        match item {
            StreamItem::Text(text) if terminal => StreamItem::FinalText(text),
            StreamItem::Skip if terminal => StreamItem::Done,
            item => item,
        }
    }

    fn completion(self, value: &Value, requested_model: &str) -> Result<CompleteResult, String> {
        self.check_finish(value)?;
        let text = match self {
            Self::OpenAi => openai::extract_openai_text(value)?,
            Self::OpenAiResponses => unreachable!("Responses always streams"),
            Self::Anthropic => anthropic::text(value)?,
            Self::Gemini => gemini::text(value)?,
            Self::Ollama => ollama::text(value)?,
        };
        let model = if self == Self::Gemini {
            gemini::model_name(requested_model)
        } else {
            value
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or(requested_model)
        };
        Ok(CompleteResult {
            text,
            model: model.into(),
        })
    }
}

impl PreparedTarget {
    /// A fallback is just a route. No body or attachment is built until a 404.
    pub(in crate::byok) fn endpoints(&self, stream: bool) -> (Endpoint, Option<Endpoint>) {
        use Protocol::*;
        let base = &self.base_url;
        if self.auth_mode == AuthMode::OAuth {
            return (OpenAiResponses.endpoint(format!("{base}/responses")), None);
        }
        let (protocol, (url, fallback)) = match self.kind {
            ProviderKind::Openai
            | ProviderKind::Groq
            | ProviderKind::Xai
            | ProviderKind::OpenaiCompat
            | ProviderKind::ManagedLocal => {
                (OpenAi, openai::urls(self.kind, base, "chat/completions"))
            }
            ProviderKind::Anthropic | ProviderKind::AnthropicCompat => {
                (Anthropic, anthropic::urls(self.kind, base, "messages"))
            }
            ProviderKind::Gemini => {
                let model = gemini::model_name(&self.model);
                let action = if stream {
                    "streamGenerateContent"
                } else {
                    "generateContent"
                };
                (Gemini, (format!("{base}/models/{model}:{action}"), None))
            }
            ProviderKind::Ollama => {
                let root = ollama::root(base);
                return (
                    Ollama.endpoint(format!("{root}/api/chat")),
                    Some(OpenAi.endpoint(format!("{root}/v1/chat/completions"))),
                );
            }
        };
        (
            protocol.endpoint(url),
            fallback.map(|url| protocol.endpoint(url)),
        )
    }

    /// Keep retries before the response reader: once a server accepts the
    /// request, even the very first stream event can only succeed or fail.
    pub(in crate::byok) async fn open_response(
        &self,
        client: &Client,
        prompt: &Prompt<'_>,
        temperature: Option<f32>,
        stream: bool,
    ) -> Result<(Response, Protocol), String> {
        let (mut endpoint, mut fallback) = self.endpoints(stream);
        let mut temperature = self.effective_temperature(temperature);
        let mut sse_query;
        let query = if endpoint.protocol == Protocol::Gemini && stream {
            sse_query = self.query.clone();
            sse_query.push(("alt".into(), "sse".into()));
            &sse_query
        } else {
            &self.query
        };
        let provider = ProviderClient {
            client: self
                .local_server
                .as_ref()
                .map_or(client, |server| &server.client),
            headers: &self.headers,
            query,
            auth_mode: self.auth_mode,
        };
        loop {
            // RequestBuilder serializes immediately. Drop large JSON values
            // before waiting on the network or preparing a different route.
            let request = provider.post(
                &endpoint.url,
                &endpoint.protocol.body(self, prompt, temperature, stream),
            );
            match send_request(request, self.auth_mode).await {
                Ok(response) => return Ok((response, endpoint.protocol)),
                Err(error) if error.rejects_temperature && temperature.is_some() => {
                    temperature = None;
                    self.remember_temperature_refused();
                }
                Err(error) if error.status == Some(StatusCode::NOT_FOUND) => {
                    endpoint = fallback.take().ok_or(error.message)?;
                }
                Err(error) => return Err(error.message),
            }
        }
    }

    pub(crate) async fn complete(
        &self,
        client: &Client,
        system: &str,
        user: &str,
        temperature: Option<f32>,
    ) -> Result<CompleteResult, String> {
        if self.auth_mode == AuthMode::OAuth {
            return self
                .stream(client, system, user, temperature, &mut |_| {})
                .await;
        }
        let prompt = Prompt {
            system,
            user,
            attachment: None,
        };
        let (response, protocol) = self
            .open_response(client, &prompt, temperature, false)
            .await?;
        protocol.completion(&read_json(response).await?, &self.model)
    }
}

#[test]
fn token_limits_reject_partial_answers_in_both_modes() {
    use serde_json::json;
    for (format, value) in [
        (
            Protocol::OpenAi,
            json!({"choices":[{"finish_reason":"length","message":{"content":"x"}}]}),
        ),
        (
            Protocol::Gemini,
            json!({"candidates":[{"finishReason":"MAX_TOKENS","content":{"parts":[{"text":"x"}]}}]}),
        ),
        (
            Protocol::Anthropic,
            json!({"stop_reason":"max_tokens","content":[{"type":"text","text":"x"}]}),
        ),
        (
            Protocol::Ollama,
            json!({"done":true,"done_reason":"length","message":{"content":"x"}}),
        ),
    ] {
        assert!(
            matches!(format.completion(&value,"m"),Err(e) if e.starts_with(ERROR_PREFIX_STREAM_INTERRUPTED))
        );
        let event = if format == Protocol::Anthropic {
            json!({"type":"message_delta","delta":value})
        } else {
            value
        };
        assert!(
            matches!(format.stream_item(&event),StreamItem::Error(e) if e.starts_with(ERROR_PREFIX_STREAM_INTERRUPTED))
        );
    }
}
