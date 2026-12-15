mod sse;

use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::Client;
use serde::Deserialize;

use crate::byok::PreparedTarget;
use crate::byok::http::map_reqwest_error;
use crate::byok::providers::{Prompt, Protocol};
use crate::byok::types::{
    CompleteResult, EMPTY_RESPONSE, ERROR_PREFIX_STREAM_INTERRUPTED, ProviderKind,
};

pub(super) use sse::StreamItem;
use sse::{LineSplitter, parse_stream_line};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentInput {
    pub(super) name: String,
    pub(super) mime_type: String,
    pub(super) data: String,
}

impl std::fmt::Debug for AttachmentInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttachmentInput")
            .field("mime_type", &self.mime_type)
            .finish_non_exhaustive()
    }
}

impl AttachmentInput {
    pub(crate) fn is_pdf(&self) -> bool {
        self.mime_type == "application/pdf"
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        const MAX_BYTES: usize = 10 * 1024 * 1024;
        let invalid = || "添付ファイルの形式を確認してください。".to_string();
        if self.data.len() > MAX_BYTES.div_ceil(3) * 4 {
            return Err("10 MB 以下のファイルを選択してください。".into());
        }
        let bytes = STANDARD.decode(&self.data).map_err(|_| invalid())?;
        if bytes.len() > MAX_BYTES {
            return Err("10 MB 以下のファイルを選択してください。".into());
        }
        let matches_type = match self.mime_type.as_str() {
            "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "image/jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
            "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
            "image/gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
            "application/pdf" => bytes.starts_with(b"%PDF-"),
            _ => false,
        };
        if !matches_type {
            return Err(invalid());
        }
        Ok(())
    }

    pub(super) fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime_type, self.data)
    }
}

impl PreparedTarget {
    pub(crate) async fn stream(
        &self,
        client: &Client,
        system: &str,
        user: &str,
        temperature: Option<f32>,
        on_delta: &mut (dyn FnMut(&str) + Send),
    ) -> Result<CompleteResult, String> {
        self.collect_stream(client, system, user, None, temperature, on_delta)
            .await
    }

    pub(crate) async fn stream_with_attachment(
        &self,
        client: &Client,
        system: &str,
        user: &str,
        attachment: &AttachmentInput,
        temperature: Option<f32>,
        on_delta: &mut (dyn FnMut(&str) + Send),
    ) -> Result<CompleteResult, String> {
        self.collect_stream(
            client,
            system,
            user,
            Some(attachment),
            temperature,
            on_delta,
        )
        .await
    }

    async fn collect_stream(
        &self,
        client: &Client,
        system: &str,
        user: &str,
        attachment: Option<&AttachmentInput>,
        temperature: Option<f32>,
        on_delta: &mut (dyn FnMut(&str) + Send),
    ) -> Result<CompleteResult, String> {
        let mut text = String::new();
        self.stream_deltas(
            client,
            system,
            user,
            attachment,
            temperature,
            &mut |piece| {
                text.push_str(piece);
                on_delta(piece);
            },
        )
        .await?;
        Ok(CompleteResult {
            text,
            model: self.model.clone(),
        })
    }

    /// A turn already retains its filtered output. Do not retain the raw answer as well.
    pub(crate) async fn stream_deltas(
        &self,
        client: &Client,
        system: &str,
        user: &str,
        attachment: Option<&AttachmentInput>,
        temperature: Option<f32>,
        on_delta: &mut (dyn FnMut(&str) + Send),
    ) -> Result<(), String> {
        if let Some(file) = attachment {
            if self.translation_only || self.kind == ProviderKind::ManagedLocal {
                return Err("このモデルは添付ファイルに対応していません。".into());
            }
            if file.is_pdf() && !self.kind.spec().supports_pdf {
                return Err("このプロバイダーは PDF の添付に対応していません。".into());
            }
        }
        let prompt = Prompt {
            system,
            user,
            attachment,
        };
        let (response, protocol) = self
            .open_response(client, &prompt, temperature, true)
            .await?;
        read_stream(response, protocol, on_delta).await
    }
}

/// Forward pieces as they arrive, validating completion without another output buffer.
async fn read_stream(
    mut resp: reqwest::Response,
    format: Protocol,
    on_delta: &mut (dyn FnMut(&str) + Send),
) -> Result<(), String> {
    let mut splitter = LineSplitter::default();
    let mut has_text = false;
    let mut finished = false;
    while !finished {
        let Some(chunk) = resp.chunk().await.map_err(|e| map_reqwest_error(&e))? else {
            break;
        };
        for line in splitter.push(&chunk)? {
            finished =
                apply_stream_item(parse_stream_line(format, &line), &mut has_text, on_delta)?;
            if finished {
                break;
            }
        }
    }
    if !finished && let Some(line) = splitter.finish() {
        finished = apply_stream_item(parse_stream_line(format, &line), &mut has_text, on_delta)?;
    }
    // OpenAI Responses API (SIWC) must only be treated as successful after an explicit
    // `response.completed` terminal event; an interrupted stream must error instead of
    // returning partial text as a completed translation.
    if format == Protocol::OpenAiResponses && !finished {
        return Err(format!(
            "{ERROR_PREFIX_STREAM_INTERRUPTED}応答ストリームが完了イベントを受け取る前に中断されました。"
        ));
    }
    if !has_text {
        return Err(EMPTY_RESPONSE.to_string());
    }
    Ok(())
}

/// Returns whether the stream said it is over.
fn apply_stream_item(
    item: StreamItem,
    has_text: &mut bool,
    on_delta: &mut (dyn FnMut(&str) + Send),
) -> Result<bool, String> {
    match item {
        StreamItem::Text(piece) => {
            *has_text |= !piece.trim().is_empty();
            on_delta(&piece);
            Ok(false)
        }
        StreamItem::Done => Ok(true),
        StreamItem::Error(message) => Err(message),
        StreamItem::Skip => Ok(false),
    }
}

#[cfg(test)]
mod tests;
