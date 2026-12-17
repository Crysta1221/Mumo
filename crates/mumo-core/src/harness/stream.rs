use std::time::Instant;

use reqwest::Client;
use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;

use crate::byok::PreparedTarget;

use super::guardrails;

/// What the frontend hears while a turn runs. The final reply still comes back as the command's result.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TurnEvent {
    /// An answer that has passed the output check.
    Delta {
        text: String,
    },
    DocumentProgress {
        completed: usize,
        total: usize,
    },
}

#[derive(Clone)]
pub(super) struct Sink {
    channel: Option<UnboundedSender<TurnEvent>>,
    started: Instant,
}

impl Sink {
    pub(super) fn new(channel: UnboundedSender<TurnEvent>, started: Instant) -> Self {
        Self {
            channel: Some(channel),
            started,
        }
    }

    pub(super) fn silent() -> Self {
        Self {
            channel: None,
            started: Instant::now(),
        }
    }

    fn send(&self, event: TurnEvent) {
        if let Some(channel) = &self.channel {
            let _ = channel.send(event);
        }
    }

    /// Timings of a turn, for finding out where the time goes. Development builds only.
    pub(super) fn trace(&self, label: &str) {
        if self.channel.is_some() && cfg!(debug_assertions) {
            eprintln!(
                "[harness] {label}: {} ms",
                self.started.elapsed().as_millis()
            );
        }
    }
}

/// Drops `<think>...</think>` from a stream. A tag can arrive in two pieces, so the tail that might still become a tag
/// is held back until the next piece settles it.
#[derive(Default)]
struct ThinkFilter {
    inside: bool,
    pending: String,
}

impl ThinkFilter {
    fn push(&mut self, piece: &str) -> String {
        self.pending.push_str(piece);
        let mut out = String::new();
        loop {
            let tag = if self.inside { "</think>" } else { "<think>" };
            let lower = self.pending.to_ascii_lowercase();
            if let Some(idx) = lower.find(tag) {
                if !self.inside {
                    out.push_str(&self.pending[..idx]);
                }
                self.pending.drain(..idx + tag.len());
                self.inside = !self.inside;
                continue;
            }
            let keep = (1..tag.len())
                .rev()
                .find(|&n| {
                    let start = lower.len().saturating_sub(n);
                    lower.len() >= n
                        && lower.is_char_boundary(start)
                        && tag.starts_with(&lower[start..])
                })
                .unwrap_or(0);
            let cut = self.pending.len() - keep;
            if !self.inside {
                out.push_str(&self.pending[..cut]);
            }
            self.pending.drain(..cut);
            return out;
        }
    }

    fn finish(&mut self) -> String {
        let rest = std::mem::take(&mut self.pending);
        if self.inside { String::new() } else { rest }
    }
}

/// Turns the pieces of a streamed answer into text for the screen: reasoning is dropped, leading blanks are skipped,
/// and, when asked for, a first line `LANG: <language>` is taken out and kept apart.
struct TextStream {
    think: ThinkFilter,
    head: String,
    head_done: bool,
    lang: Option<String>,
    text: String,
    on_text: Box<dyn FnMut(&str) + Send>,
}

impl TextStream {
    fn new(expect_lang: bool, on_text: impl FnMut(&str) + Send + 'static) -> Self {
        Self {
            think: ThinkFilter::default(),
            head: String::new(),
            head_done: !expect_lang,
            lang: None,
            text: String::new(),
            on_text: Box::new(on_text),
        }
    }

    fn push(&mut self, raw: &str) {
        let visible = self.think.push(raw);
        self.accept(&visible);
    }

    fn accept(&mut self, visible: &str) {
        if visible.is_empty() {
            return;
        }
        if self.head_done {
            self.emit(visible);
        } else {
            self.head.push_str(visible);
            self.settle_head(false);
        }
    }

    fn emit(&mut self, piece: &str) {
        // Nothing is shown until there is something to show, so the answer never starts with blank lines.
        let piece = if self.text.is_empty() {
            piece.trim_start()
        } else {
            piece
        };
        if piece.is_empty() {
            return;
        }
        self.text.push_str(piece);
        (self.on_text)(piece);
    }

    /// Decides whether the beginning of the answer is the `LANG:` line, holding output back only while that is open.
    fn settle_head(&mut self, at_end: bool) {
        const KEY: &str = "LANG:";
        let head = self.head.trim_start().to_string();
        if !at_end && head.len() < KEY.len() && KEY.starts_with(head.as_str()) {
            return;
        }
        if let Some(after) = head.strip_prefix(KEY) {
            if let Some(newline) = after.find('\n') {
                let name = after[..newline].trim();
                if !name.is_empty() {
                    self.lang = Some(name.to_string());
                }
                let rest = after[newline + 1..].to_string();
                self.head.clear();
                self.head_done = true;
                self.emit(&rest);
                return;
            }
            if at_end {
                let name = after.trim();
                if !name.is_empty() {
                    self.lang = Some(name.to_string());
                }
                self.head.clear();
                self.head_done = true;
                return;
            }
            if after.len() <= 80 {
                return;
            }
        }
        // Not the marker after all: it was the answer from the start.
        self.head.clear();
        self.head_done = true;
        self.emit(&head);
    }

    fn finish(mut self) -> (String, Option<String>) {
        let tail = self.think.finish();
        self.accept(&tail);
        if !self.head_done {
            self.settle_head(true);
        }
        self.text.truncate(self.text.trim_end().len());
        (self.text, self.lang)
    }
}

pub(super) enum StreamOutput<'a> {
    Markdown {
        attachment: Option<&'a crate::byok::AttachmentInput>,
    },
    TitledMarkdown,
    Translation {
        expect_lang: bool,
    },
}

/// Returns the checked answer and optional metadata (a detected language or discussion title).
/// Markdown sent to the UI excludes that metadata.
pub(super) async fn stream_text(
    target: &PreparedTarget,
    client: &Client,
    system_prompt: &str,
    user_prompt: &str,
    temperature: f32,
    sink: &Sink,
    output: StreamOutput<'_>,
) -> Result<(String, Option<String>), String> {
    let (show, expect_lang, attachment) = match output {
        StreamOutput::Markdown { attachment } => (true, false, attachment),
        StreamOutput::TitledMarkdown => (true, false, None),
        StreamOutput::Translation { expect_lang } => (false, expect_lang, None),
    };
    let sink_for_text = sink.clone();
    let mut first = true;
    let mut stream = TextStream::new(expect_lang, move |_| {
        if first {
            first = false;
            sink_for_text.trace("first token");
        }
    });
    // PLaMo's template reads the system message as a language name, not as instructions.
    let system = if target
        .local_profile
        .is_some_and(|profile| profile.translation_only())
        || (target.uses_plamo_ollama_template() && matches!(system_prompt, "English" | "Japanese"))
    {
        system_prompt.to_owned()
    } else {
        guardrails::protected_prompt(system_prompt)
    };
    target
        .stream_deltas(
            client,
            &system,
            user_prompt,
            attachment,
            Some(temperature),
            &mut |piece| stream.push(piece),
        )
        .await
        .map_err(|error| guardrails::filter_provider_error(&system, error))?;
    let (text, lang) = stream.finish();
    guardrails::check_output(&system, &text)?;
    if let Some(lang) = &lang {
        guardrails::check_output(&system, lang)?;
    }
    let (text, metadata) = if matches!(output, StreamOutput::TitledMarkdown) {
        let (body, title) = split_discussion_title(&text);
        (body.to_owned(), title)
    } else {
        (text, lang)
    };
    if show && sink.channel.is_some() && !text.is_empty() {
        sink.send(TurnEvent::Delta { text: text.clone() });
    }
    Ok((text, metadata))
}

fn split_discussion_title(text: &str) -> (&str, Option<String>) {
    use unicode_segmentation::UnicodeSegmentation as _;

    let Some(header) = text.strip_prefix("TITLE:") else {
        return (text, None);
    };
    let (title, answer) = header.split_once('\n').unwrap_or((header, ""));
    let title = title.trim().trim_matches(['"', '*']).trim();
    let safe = !title.is_empty()
        && !title.contains(['<', '>'])
        && !title.chars().any(char::is_control)
        && title.graphemes(true).take(43).count() <= 42;
    (answer.trim_start(), safe.then(|| title.to_owned()))
}

#[cfg(test)]
mod tests;
