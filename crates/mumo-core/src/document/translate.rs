use std::collections::HashMap;

use anyhow::{Result, anyhow, bail, ensure};
use tokio_util::sync::CancellationToken;
use unicode_normalization::UnicodeNormalization;

use crate::{
    byok::{
        EMPTY_RESPONSE, PreparedTarget, build_completion_client,
        http::is_loopback_url,
        managed_local::{Profile, local_models_list},
        prepare_target,
        types::{AuthMode, ProviderKind, ProviderTarget},
    },
    harness::{
        turn::{alternate_document_translation, translate_document_chunk},
        types::{HarnessReplyOutput, ModeId, RunTurnInput},
    },
    paths::AppPaths,
};

use super::{DocumentPage, DocumentReply, PdfDocument};

pub async fn translate(
    document: &PdfDocument,
    paths: &AppPaths,
    mut input: RunTurnInput,
    cancel: &CancellationToken,
    mut progress: impl FnMut(usize, usize),
) -> Result<DocumentReply> {
    prepare_document_input(&mut input);
    let config = &input.mode_targets.translate;
    let provider = config
        .provider
        .as_ref()
        .ok_or_else(|| anyhow!("翻訳モデルを選択してください。"))?;
    let local = supports_context(paths, provider);
    let mut reply = DocumentReply::new(config.target_lang.clone(), document.pages().to_vec());
    let mut translator = PassageTranslator::new(paths, input).map_err(anyhow::Error::msg)?;
    let mut cached: HashMap<(&str, Option<String>), Option<String>> = HashMap::new();
    let mut skipped = 0;
    let mut translated = 0;
    progress(0, reply.pages.len());
    for (index, page) in reply.pages.iter_mut().enumerate() {
        ensure!(!cancel.is_cancelled(), "PDFの翻訳を中止しました。");
        for (i, block) in page.blocks.iter_mut().enumerate().filter(|(_, b)| !b.fixed) {
            let context = local
                .then(|| passage_context(&document.pages()[0], &document.pages()[index], i))
                .flatten();
            let source = document.pages()[index].blocks[i].source.as_str();
            let key = (source, context);
            let result = if let Some(s) = cached.get(&key) {
                s.clone()
            } else {
                translator.input.document_context.clone_from(&key.1);
                let text = match tokio::select! {
                    biased;
                    _ = cancel.cancelled() => bail!("PDFの翻訳を中止しました。"),
                    result = translator.translate_text(source) => result,
                } {
                    Ok(text) if text.is_empty() => None,
                    Ok(text) => Some(text),
                    Err(error) if error == EMPTY_RESPONSE => None,
                    Err(error) => bail!("{error}"),
                };
                cached.insert(key, text.clone());
                text
            };
            if let Some(text) = result {
                block.translation = text;
                translated += 1;
            } else {
                skipped += 1;
            }
        }
        progress(index + 1, document.pages().len());
    }
    if translated == 0 && skipped > 0 {
        bail!("{EMPTY_RESPONSE}");
    }
    ensure!(translated > 0, "翻訳できる横書きテキストがありません。");
    reply.untranslated_passages = (skipped > 0).then_some(skipped);
    Ok(reply)
}

fn prepare_document_input(input: &mut RunTurnInput) {
    input.current_mode = ModeId::Translate;
    input.auto_mode = false;
    input.attachment = None;
    input.history.clear();
    input.quote = None;
    input.change_language = None;
    input.change_language_eng = None;
    input.change_style_name = None;
    input.change_style_instruction = None;
    input.mode_targets.translate.show_notes = false;
}

fn supports_context(paths: &AppPaths, provider: &ProviderTarget) -> bool {
    if provider.kind == ProviderKind::ManagedLocal {
        !provider.translation_only
            || local_models_list(paths)
                .unwrap_or_default()
                .iter()
                .any(|m| {
                    m.id == provider.model
                        && matches!(
                            m.profile,
                            Profile::Plamo | Profile::Index | Profile::Hunyuan
                        )
                })
    } else {
        !provider.translation_only
            && provider.auth_mode != AuthMode::OAuth
            && is_loopback_url(&provider.base_url)
    }
}

/// Translates one editable passage with the same context and model as the PDF.
pub async fn translate_passage(
    paths: &AppPaths,
    mut input: RunTurnInput,
    pages: &[DocumentPage],
    page: usize,
    block: usize,
    alternative: bool,
) -> Result<String, String> {
    let page = pages.get(page).ok_or("元のページが見つかりません。")?;
    let passage = page
        .blocks
        .get(block)
        .filter(|block| !block.fixed)
        .ok_or("翻訳するテキストが見つかりません。")?;
    prepare_document_input(&mut input);
    let config = &input.mode_targets.translate;
    let provider = config
        .provider
        .as_ref()
        .ok_or("翻訳モデルを選択してください。")?;
    input.document_context = if supports_context(paths, provider) {
        passage_context(&pages[0], page, block)
    } else {
        None
    };
    if !alternative {
        return PassageTranslator::new(paths, input)?
            .translate_text(&passage.source)
            .await;
    }
    if provider.translation_only {
        return Err("この翻訳モデルでは別の訳を提案できません。".into());
    }
    let source_lower = passage.source.to_lowercase();
    let glossary: Vec<_> = input
        .glossary_entries
        .iter()
        .filter(|entry| {
            input.glossary_enabled && source_lower.contains(&entry.source.to_lowercase())
        })
        .map(|entry| {
            serde_json::json!({
                "source": entry.source, "target": entry.target, "note": entry.note
            })
        })
        .collect();
    let prompt = serde_json::json!({
        "Source": passage.source,
        "Current translation": passage.translation,
        "Target": config.target_lang_eng,
        "Style": config.style_instruction,
        "Glossary": glossary,
        "Reference context": input.document_context,
    });
    alternate_document_translation(paths, provider, &prompt.to_string()).await
}

/// A document keeps one immutable provider choice and one copy of its glossary.
/// Prepare lazily so empty PDFs and cancelled requests never start a local server.
struct PassageTranslator<'a> {
    paths: &'a AppPaths,
    input: RunTurnInput,
    client: reqwest::Client,
    target: Option<PreparedTarget>,
}

impl<'a> PassageTranslator<'a> {
    fn new(paths: &'a AppPaths, input: RunTurnInput) -> Result<Self, String> {
        Ok(Self {
            paths,
            input,
            client: build_completion_client()?,
            target: None,
        })
    }

    async fn translate_text(&mut self, source: &str) -> Result<String, String> {
        let mut parts = Vec::new();
        for chunk in chunks(source) {
            let (mut text, can_retry) = match self.request_passage(chunk, false).await {
                Err(error) if error == EMPTY_RESPONSE => self.request_passage(chunk, false).await,
                result => result,
            }?;
            if can_retry
                && comparable(&text) == comparable(chunk)
                && chunk
                    .chars()
                    .filter(|ch| ch.is_alphabetic())
                    .nth(1)
                    .is_some()
                && let Ok((retry, _)) = self.request_passage(chunk, true).await
            {
                text = retry;
            }
            parts.push(text);
        }
        Ok(parts.join("\n"))
    }

    async fn request_passage(
        &mut self,
        chunk: &str,
        retry: bool,
    ) -> Result<(String, bool), String> {
        self.input.document_passage_retry = retry;
        let target = match &self.target {
            Some(target) if target.reusable_for_passage() => target,
            _ => {
                let provider = self
                    .input
                    .mode_targets
                    .translate
                    .provider
                    .as_ref()
                    .ok_or("翻訳モデルを選択してください。")?;
                self.target
                    .insert(prepare_target(self.paths, provider).await?)
            }
        };
        match translate_document_chunk(target, &self.client, &self.input, chunk).await? {
            HarnessReplyOutput::Translation {
                text,
                source,
                target,
                translation_only,
                ..
            } if !text.trim().is_empty() => {
                Ok((text.trim().into(), source != target && !translation_only))
            }
            HarnessReplyOutput::Translation { .. } => Err(EMPTY_RESPONSE.into()),
            _ => Err("訳文を取得できませんでした。".into()),
        }
    }
}

fn comparable(s: &str) -> String {
    s.nfc()
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn chunks(mut s: &str) -> Vec<&str> {
    let mut result = Vec::new();
    while let Some((limit, _)) = s.char_indices().nth(2400) {
        let window = &s[..limit];
        let end = window
            .rfind(char::is_whitespace)
            .filter(|i| *i > limit / 2)
            .unwrap_or(limit);
        result.push(s[..end].trim());
        s = s[end..].trim_start();
    }
    if !s.trim().is_empty() {
        result.push(s.trim());
    }
    result
}

fn passage_context(opening: &DocumentPage, page: &DocumentPage, i: usize) -> Option<String> {
    let source = &page.blocks[i].source;
    if source.chars().count() > 160 {
        return None;
    }
    let mut excerpts = Vec::new();
    for block in opening.blocks.iter().filter(|b| !b.fixed).take(2).chain(
        page.blocks
            .iter()
            .skip(i.saturating_sub(2))
            .take((i + 4) - i.saturating_sub(2)),
    ) {
        if block.fixed || &block.source == source {
            continue;
        }
        let s = block.source.trim().chars().take(80).collect::<String>();
        if !s.is_empty() && !excerpts.contains(&s) {
            excerpts.push(s);
        }
    }
    (!excerpts.is_empty()).then(|| excerpts.join("\n"))
}
