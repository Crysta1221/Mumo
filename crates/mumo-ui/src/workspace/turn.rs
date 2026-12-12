use crate::preferences;

use super::{Workspace, now_millis};
use super::{attachment, render::near_bottom};
use crate::turn_config;
use gpui_kit::{AppContext as _, ClipboardItem, Context, Entity, Window};
use mumo_core::{
    byok::types::ByokErrorKind,
    harness::{
        stream::TurnEvent,
        turn::byok_run_turn,
        types::{LearnKind, ModeId, QuoteInput},
    },
    language::find_language,
    storage::{ChatMessage, Mode, SessionFile, session_pdfs::PdfLocation},
    style::AUTO_STYLE,
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;
use uuid::Uuid;

use mumo_core::harness::types::RunTurnInput;

pub(super) struct RunningTurn {
    pub(super) user: Arc<ChatMessage>,
    pub(super) stream: Entity<crate::message::StreamView>,
    pub(super) task: tokio::task::AbortHandle,
    pub(super) retrying: Option<String>,
    pub(super) started_at: Instant,
}

struct CompletedTurn {
    messages: [ChatMessage; 2],
    updated_at: i64,
    switch_mode: Option<Mode>,
    save_error: Option<String>,
    retrying: bool,
}

struct PreparedTurn {
    session_id: String,
    new_session: Option<SessionFile>,
    user: ChatMessage,
    answer_id: String,
    input: RunTurnInput,
    reference: String,
    file: Option<attachment::Attachment>,
    retrying: bool,
    preserve_draft: bool,
}

impl Workspace {
    pub(super) fn send(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(text, None, window, cx);
    }

    pub(super) fn dispatch(
        &mut self,
        text: String,
        drill: Option<LearnKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_turn(text, drill, false, window, cx);
    }

    pub(super) fn send_attachment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch_turn(String::new(), None, true, window, cx);
    }

    fn dispatch_turn(
        &mut self,
        text: String,
        drill: Option<LearnKind>,
        preserve_draft: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reading_attachment
            || self.loading.is_some()
            || self
                .session
                .as_ref()
                .is_some_and(|file| self.jobs.contains_key(&file.id))
        {
            return;
        }
        let turn_mode = if drill.is_some() {
            Mode::Learn
        } else {
            self.mode
        };
        // A staged image can outlive the model or mode it was attached under.
        if drill.is_none()
            && let Some(file) = &self.attachment
            && let attachment::AttachmentDispatch::Blocked(reason) =
                attachment::decide_attachment_dispatch(
                    turn_mode,
                    file.is_pdf(),
                    &self.setup_state(turn_mode),
                    self.composer.read(cx).attachment_support(),
                )
        {
            self.handle_blocked_attachment(reason, window, cx);
            return;
        }
        let Some(active_model_snap) = self.active_model(turn_mode).cloned() else {
            let state = self.setup_state(turn_mode);
            self.handle_send_blocked(&state, window, cx);
            return;
        };
        let reference = active_model_snap.reference.clone();
        let mut input = turn_config::run_input(
            self.mode,
            &self.settings,
            text.clone(),
            self.session
                .as_ref()
                .map_or(&[], |file| file.messages.as_slice()),
            |mode| self.active_model(mode).cloned(),
        );
        if let Some(kind) = drill {
            input.current_mode = ModeId::Learn;
            input.mode_targets.learn.learn_kind = Some(kind);
        }
        let quote = self.quote.take();
        let origin_target = self.quote_origin_target.take();
        if self.mode == Mode::Translate
            && let Some(q) = &quote
            && q.intent == "adjust"
        {
            let (_, current_target) = turn_config::pair(&self.settings, Mode::Translate);
            if origin_target
                .as_deref()
                .is_some_and(|prev| prev != current_target)
            {
                input.change_language = Some(current_target.to_owned());
                input.change_language_eng = Some(
                    find_language(current_target)
                        .map_or(current_target, |l| l.english)
                        .to_owned(),
                );
            }
            let current_style =
                turn_config::string(self.settings.extra.get("translate"), "style", AUTO_STYLE);
            if current_style != AUTO_STYLE && q.style.as_deref() != Some(current_style) {
                input.change_style_name = Some(current_style.to_owned());
                input.change_style_instruction = turn_config::style_instruction(
                    &self.settings,
                    Mode::Translate,
                    Some(&active_model_snap),
                );
            }
        }
        input.quote = quote;

        let file = if drill.is_some() {
            None
        } else {
            self.attachment_request = self.attachment_request.wrapping_add(1);
            self.attachment.take()
        };
        let created_at = now_millis();
        if self.session.is_none() {
            self.session = Some(SessionFile {
                id: Uuid::new_v4().to_string(),
                title: session_title(&text, file.as_ref().map(|file| file.name.as_str())),
                created_at,
                updated_at: Some(created_at),
                messages: Vec::new(),
                extra: Default::default(),
            });
            self.session_needs_creation = true;
        }
        let session = self.session.as_ref().expect("turn has a session");
        let new_session = self.session_needs_creation.then(|| session.clone());
        let session_id = session.id.clone();
        let message_id = Uuid::new_v4().to_string();

        let mut user_extra = std::collections::BTreeMap::new();
        if let Some(quote) = &input.quote {
            let mut preview = json!({ "text": quote.text });
            if let Some(style) = &input.change_style_name {
                preview["style"] = json!(style);
            }
            if let Some(language) = &input.change_language {
                preview["language"] = json!(language);
            }
            user_extra.insert("quote".into(), preview);
        }
        if turn_mode == Mode::Learn {
            let kind_str = match drill {
                Some(LearnKind::Drill) => preferences::DRILL,
                Some(LearnKind::Explain) => preferences::EXPLAIN,
                Some(LearnKind::Correction) => preferences::CORRECTION,
                None => turn_config::string(
                    self.settings.extra.get("learn"),
                    "kind",
                    preferences::CORRECTION,
                ),
            };
            user_extra.insert("learnKind".into(), json!(kind_str));
        }

        let user = ChatMessage::User {
            id: message_id.clone(),
            mode: turn_mode,
            text,
            attachment: file
                .as_ref()
                .map(|file| file.metadata(&session_id, &message_id)),
            extra: user_extra,
        };
        if let Some(model) = &mut self.model_override {
            model.session = Some(session_id.clone());
        }
        self.toast = None;

        self.start_turn(
            PreparedTurn {
                session_id,
                new_session,
                user,
                answer_id: Uuid::new_v4().to_string(),
                input,
                reference,
                file,
                retrying: false,
                preserve_draft,
            },
            window,
            cx,
        );
    }

    pub(super) fn retry_message(
        &mut self,
        message_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        if self.loading.is_some() || self.jobs.contains_key(&session.id) {
            return;
        }
        let Some(answer_index) = session.messages.iter().position(
            |message| matches!(message, ChatMessage::Assistant { id, .. } if id == message_id),
        ) else {
            return;
        };
        if let ChatMessage::Assistant {
            reply: Some(reply), ..
        } = &session.messages[answer_index]
            && reply["code"] == "pdf_open_failed"
        {
            self.switch_mode(Mode::Translate, window, cx);
            self.pick_attachment(attachment::Picker::Pdf, window, cx);
            return;
        }
        let Some((
            user_index,
            user @ ChatMessage::User {
                mode, text, extra, ..
            },
        )) = session.messages[..answer_index]
            .iter()
            .enumerate()
            .rev()
            .find(|(_, message)| matches!(message, ChatMessage::User { .. }))
        else {
            return;
        };
        let Some(model) = self.active_model(*mode) else {
            self.show_error(
                ui_text!("workspace.turn.retry_message.retry_model_select_required"),
                cx,
            );
            return;
        };
        let history = &session.messages[..user_index];
        let mut input =
            turn_config::run_input(*mode, &self.settings, text.clone(), history, |mode| {
                self.active_model(mode).cloned()
            });
        input.auto_mode = false;
        if let Some(kind) = extra.get("learnKind").and_then(Value::as_str) {
            input.mode_targets.learn.learn_kind = Some(match kind {
                preferences::DRILL => LearnKind::Drill,
                preferences::EXPLAIN => LearnKind::Explain,
                _ => LearnKind::Correction,
            });
        }
        if let Some(quote) = extra.get("quote")
            && let Some(text) = quote["text"].as_str()
        {
            let language = quote["language"].as_str();
            let style = quote["style"].as_str();
            input.quote = Some(QuoteInput {
                text: text.to_owned(),
                intent: if *mode == Mode::Talk { "ask" } else { "adjust" }.into(),
                style: style.map(str::to_owned),
                style_instruction: None,
                target: language.map(str::to_owned),
            });
            input.change_language = language.map(str::to_owned);
            input.change_language_eng = language
                .and_then(find_language)
                .map(|lang| lang.english.to_owned());
            input.change_style_name = style.map(str::to_owned);
        }
        self.start_turn(
            PreparedTurn {
                session_id: session.id.clone(),
                new_session: None,
                user: user.clone(),
                answer_id: message_id.to_owned(),
                input,
                reference: model.reference.clone(),
                file: None,
                retrying: true,
                preserve_draft: true,
            },
            window,
            cx,
        );
    }

    fn start_turn(&mut self, turn: PreparedTurn, window: &mut Window, cx: &mut Context<Self>) {
        let PreparedTurn {
            session_id,
            new_session,
            user,
            answer_id,
            input,
            reference,
            file,
            retrying,
            preserve_draft,
        } = turn;
        let keep_draft =
            preserve_draft || file.as_ref().is_some_and(attachment::Attachment::is_pdf);
        let turn_mode = user.mode();
        let message_id = user.id().to_owned();
        let learn_kind_label = match &user {
            ChatMessage::User { extra, .. } if turn_mode == Mode::Learn => extra
                .get("learnKind")
                .and_then(Value::as_str)
                .map(str::to_owned),
            _ => None,
        };
        let document = match &user {
            ChatMessage::User {
                attachment: Some(file),
                ..
            } if file["mimeType"] == "application/pdf" => {
                Some(file["name"].as_str().unwrap_or("PDF").to_owned())
            }
            _ => None,
        };
        let stream = cx.new(|_| {
            crate::message::StreamView::new(self.scheme, turn_mode, learn_kind_label, document)
        });
        let stream_entity = stream.clone();
        let paths = self.services.paths.clone();
        let original_mode = turn_mode;
        let store = self.services.sessions.clone();
        let pending_session_id = session_id.clone();
        // The UI and worker can share even large inline attachments during streaming.
        let user = Arc::new(user);
        let pending_user = user.clone();
        let file = file.filter(attachment::Attachment::is_pdf);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

        let replacing = retrying.then(|| answer_id.clone());
        let task = self.services.runtime.spawn(async move {
            let result = async {
                let mut input = input;
                let file = match pending_user.as_ref() {
                    ChatMessage::User {
                        attachment: Some(metadata),
                        ..
                    } if metadata["mimeType"] != "application/pdf" => {
                        input.attachment = Some(attachment::image_input(metadata, retrying)?);
                        None
                    }
                    ChatMessage::User {
                        attachment: Some(metadata),
                        ..
                    } if retrying => {
                        let metadata = metadata.clone();
                        let location = PdfLocation {
                            session_id: pending_session_id.clone(),
                            message_id: message_id.clone(),
                        };
                        let pdfs = store.pdfs().clone();
                        Some(
                            tokio::task::spawn_blocking(move || {
                                attachment::Attachment::from_saved_pdf(&metadata, &pdfs, location)
                            })
                            .await
                            .map_err(|error| error.to_string())??,
                        )
                    }
                    _ => file,
                };
                if let Some(file) = file {
                    file.run_pdf(input, &paths, &store, &pending_session_id, &message_id, tx)
                        .await
                } else {
                    byok_run_turn(&paths, input, tx)
                        .await
                        .map(attachment::TurnResult::from)
                }
            }
            .await;
            let (reply_mode, reply, switch, model_ref) = match result {
                Ok(answer) => (
                    answer.mode,
                    answer.reply,
                    answer.switch_ui_mode,
                    answer.model_ref.unwrap_or(reference),
                ),
                Err(error) => {
                    let (code, message) = classify_turn_error(&error);
                    (
                        original_mode,
                        json!({ "type": "error", "code": code, "message": message }),
                        false,
                        reference,
                    )
                }
            };
            let mut pending_user = Arc::unwrap_or_clone(pending_user);
            if let ChatMessage::User { mode, .. } = &mut pending_user {
                *mode = reply_mode;
            }
            let messages = [
                pending_user,
                ChatMessage::Assistant {
                    id: answer_id,
                    mode: reply_mode,
                    reply: Some(reply),
                    model_ref: Some(model_ref),
                    extra: Default::default(),
                },
            ];
            let updated_at = now_millis();
            tokio::task::spawn_blocking(move || {
                let saved = if retrying {
                    store.replace_assistant(&pending_session_id, messages[1].clone(), updated_at)
                } else {
                    store.append_turn(
                        &pending_session_id,
                        new_session,
                        messages.clone(),
                        updated_at,
                    )
                };
                let save_error = saved.err().map(|error| {
                    ui_fmt!(
                        "workspace.turn.start_turn.history_save_error",
                        error = error
                    )
                });
                CompletedTurn {
                    messages,
                    updated_at,
                    switch_mode: switch.then_some(reply_mode),
                    save_error,
                    retrying,
                }
            })
            .await
            .map_err(|error| error.to_string())
        });

        let handle = task.abort_handle();
        self.jobs.insert(
            session_id.clone(),
            RunningTurn {
                user,
                stream,
                task: handle,
                retrying: replacing,
                started_at: Instant::now(),
            },
        );
        if !retrying {
            if !keep_draft {
                self.composer
                    .update(cx, |composer, cx| composer.clear(window, cx));
            }
            self.chat_scroll.scroll_to_bottom();
        }
        self.refresh_composer(window, cx);

        cx.spawn_in(window, async move |this, cx| {
            let timer = cx.background_executor().clone();
            while let Some(first) = rx.recv().await {
                timer.timer(Duration::from_millis(16)).await;
                let mut text = String::new();
                let mut progress = None;
                let mut collect = |event| match event {
                    TurnEvent::Delta { text: delta } => text.push_str(&delta),
                    TurnEvent::DocumentProgress { completed, total } => {
                        progress = Some((completed, total))
                    }
                };
                collect(first);
                while let Ok(event) = rx.try_recv() {
                    collect(event);
                }
                let _ = this.update_in(cx, |this, _, cx| {
                    if this
                        .session
                        .as_ref()
                        .is_some_and(|file| file.id == session_id)
                        && near_bottom(&this.chat_scroll)
                    {
                        this.chat_scroll.scroll_to_bottom();
                    }
                    stream_entity
                        .update(cx, |stream, cx| stream.update_output(&text, progress, cx));
                });
            }
            let result = task
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result);
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_turn(session_id, result, window, cx)
            });
        })
        .detach();
    }

    fn finish_turn(
        &mut self,
        session_id: String,
        result: Result<CompletedTurn, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(job) = self.jobs.remove(&session_id) else {
            return;
        };
        let streamed = job.stream.read(cx).has_text();
        match result {
            Ok(turn) => {
                if turn.save_error.is_none() {
                    self.refresh_pending_session(&session_id, window, cx);
                }
                if self
                    .session
                    .as_ref()
                    .is_some_and(|file| file.id == session_id)
                    && let ChatMessage::Assistant {
                        reply: Some(reply), ..
                    } = &turn.messages[1]
                    && reply["type"] == "error"
                {
                    let code = reply["code"].as_str().unwrap_or("");
                    if code == "oauth_reauth_required" {
                        // Refresh provider readiness so the composer immediately shows the reauth CTA.
                        self.reload_models(window, cx);
                    }
                    let toast_text = if code == "chatgpt_usage_limit" {
                        ui_text!("workspace.turn.usage_limit_hint").to_owned()
                    } else {
                        reply["message"]
                            .as_str()
                            .or_else(|| reply["error"].as_str())
                            .unwrap_or(ui_text!("messages.error_reply_card.error"))
                            .to_owned()
                    };
                    self.show_error(toast_text, cx);
                }
                if let Some(file) = self.session.as_mut().filter(|file| file.id == session_id) {
                    self.session_needs_creation &= turn.save_error.is_some();
                    if near_bottom(&self.chat_scroll) {
                        self.chat_scroll.scroll_to_bottom();
                    }
                    if let Some(mode) = turn.switch_mode {
                        self.mode = mode;
                    }
                    if self.settings.extra.get("autoCopy").and_then(Value::as_bool) == Some(true)
                        && let ChatMessage::Assistant {
                            reply: Some(reply), ..
                        } = &turn.messages[1]
                        && reply["type"] == "translation"
                        && let Some(text) = reply["text"].as_str()
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                    }
                    if !streamed {
                        self.reply_arrival =
                            Some((turn.messages[1].id().to_owned(), Instant::now()));
                    }
                    if turn.retrying {
                        let [_, reply] = turn.messages;
                        file.replace_assistant(reply, turn.updated_at);
                    } else {
                        file.append_turn(turn.messages, turn.updated_at);
                    }
                }
                if let Some(err) = turn.save_error {
                    self.show_error(err, cx);
                }
            }
            Err(error) => self.show_error(error, cx),
        }
        self.reload_history(window, cx);
        self.refresh_composer(window, cx);
    }
}

fn classify_turn_error(raw: &str) -> (&'static str, String) {
    if let Some(rest) = raw.strip_prefix(attachment::PDF_OPEN_ERROR_PREFIX) {
        return ("pdf_open_failed", rest.trim().to_owned());
    }
    let clean = ByokErrorKind::strip_prefix(raw).to_owned();
    let code = match ByokErrorKind::classify(raw) {
        ByokErrorKind::OAuthReauthRequired => "oauth_reauth_required",
        ByokErrorKind::ChatGptUsageLimitReached => "chatgpt_usage_limit",
        ByokErrorKind::ChatGptUsageUnavailable | ByokErrorKind::ChatGptNotEligible => {
            "chatgpt_usage_unavailable"
        }
        _ => "request_failed",
    };
    (code, clean)
}

fn session_title(text: &str, attached: Option<&str>) -> String {
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .map(str::trim)
        .or(attached)
        .unwrap_or(ui_text!("workspace.turn.new_conversation"));
    let mut graphemes = line.graphemes(true);
    let mut title = graphemes.by_ref().take(42).collect::<String>();
    if graphemes.next().is_some() {
        title.push('…');
    }
    title
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turn_error_classification_separates_pdf_open_reauth_usage_limit_and_network() {
        let (code, msg) = classify_turn_error(&format!(
            "{}PDF を開けませんでした。encrypted",
            attachment::PDF_OPEN_ERROR_PREFIX
        ));
        assert_eq!(code, "pdf_open_failed");
        assert_eq!(msg, "PDF を開けませんでした。encrypted");

        let (code, msg) = classify_turn_error("MUMO_OAUTH_REAUTH:再サインインしてください。");
        assert_eq!(code, "oauth_reauth_required");
        assert_eq!(msg, "再サインインしてください。");

        let (code, msg) = classify_turn_error("MUMO_CHATGPT_USAGE_LIMIT:上限に達しました。");
        assert_eq!(code, "chatgpt_usage_limit");
        assert_eq!(msg, "上限に達しました。");

        let (code, msg) = classify_turn_error("network timeout");
        assert_eq!(code, "request_failed");
        assert_eq!(msg, "network timeout");
    }
}
