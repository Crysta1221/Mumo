use super::conversation::collect_style_marks;
use super::{QuizUi, ReplyLocation, Workspace, now_millis};
use crate::{
    document::{DocumentEvent, DocumentView, HistorySave},
    message::{CardAction, CardActionHandler, MessageState, QuizState},
    settings::SettingsSection,
    speech_controller::{SpeechControls, speech_language_code},
    turn_config::{self},
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement, Subscription,
    Window,
    base::input::{InputEvent, InputState},
    div,
};
use mumo_core::{
    document::{DocumentReply, PdfDocument},
    harness::{
        review::byok_verify_back,
        types::{LearnKind, QuoteInput, VerifyBackInput},
    },
    language::{AUTO_SOURCE, find_language},
    quiz::{Quiz, QuizAttempt, QuizQuestion, QuizResponse, judge_quiz},
    storage::{ChatMessage, Mode, SessionStore, session_pdfs::PdfLocation},
    theme::mode_palette,
};
use serde_json::{Value, json};
use std::{collections::HashMap, rc::Rc, sync::Arc};

// A queued snapshot already contains every previous edit to the document.
pub(super) struct DocumentSave {
    latest: Rc<DocumentReply>,
    state: HistorySave,
}

impl DocumentSave {
    fn queue(
        saves: &mut HashMap<ReplyLocation, Self>,
        location: &ReplyLocation,
        updated: DocumentReply,
    ) -> Option<Rc<DocumentReply>> {
        let latest = Rc::new(updated);
        let previous = saves.insert(
            location.clone(),
            Self {
                latest: latest.clone(),
                state: HistorySave::Saving,
            },
        );
        let busy = previous.is_some_and(|save| matches!(save.state, HistorySave::Saving));
        (!busy).then_some(latest)
    }

    fn newer_than(&self, written: &Rc<DocumentReply>) -> Option<Rc<DocumentReply>> {
        (!Rc::ptr_eq(&self.latest, written)).then(|| self.latest.clone())
    }
}

impl Workspace {
    pub(super) fn sync_quiz_ui(
        map: &mut HashMap<String, QuizUi>,
        specs: &[(String, bool)],
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        map.retain(|id, _| specs.iter().any(|(current, _)| current == id));
        for (id, needs_input) in specs {
            match map.get_mut(id) {
                Some(ui) => {
                    if *needs_input && ui.input.is_none() {
                        let (input, events) = make_quiz_input(id, window, cx);
                        ui.input = Some(input);
                        ui._input_events = Some(events);
                    }
                }
                None => {
                    let (input, events) = if *needs_input {
                        let (input, events) = make_quiz_input(id, window, cx);
                        (Some(input), Some(events))
                    } else {
                        (None, None)
                    };
                    map.insert(
                        id.clone(),
                        QuizUi {
                            focus: cx.focus_handle(),
                            picked: None,
                            input,
                            _input_events: events,
                        },
                    );
                }
            }
        }
    }

    pub(super) fn message(
        &self,
        message: &ChatMessage,
        [previous, next]: [Option<&ChatMessage>; 2],
        speech: &SpeechControls,
        entity: gpui_kit::WeakEntity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let palette = mode_palette(message.mode(), self.scheme);
        match message {
            ChatMessage::User { .. } => {
                let next_reply = match next {
                    Some(ChatMessage::Assistant { reply, .. }) => reply.as_ref(),
                    _ => None,
                };
                crate::message::user_message(message, next_reply, &palette, window, cx)
                    .into_any_element()
            }
            ChatMessage::Assistant {
                id,
                model_ref,
                reply: Some(reply),
                ..
            } => {
                let msg_id = id.clone();
                let on_action: CardActionHandler = Rc::new(move |action, window, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        this.card_action(&msg_id, action, window, cx);
                    });
                });
                let diff_lookup =
                    |card_index: usize| self.diff_shown.get(&(id.clone(), card_index)).copied();
                let style_marks = collect_style_marks(&self.settings);
                let style_mark_lookup = |name: &str| style_marks.get(name).map(String::as_str);
                let learn_target = turn_config::pair(&self.settings, Mode::Learn).1;

                let quiz_state = (reply["type"] == "quiz")
                    .then(|| self.quiz_ui.get(id.as_str()))
                    .flatten()
                    .map(|ui| QuizState {
                        key: id.clone(),
                        picked: ui.picked,
                        input: ui.input.clone(),
                        focus: ui.focus.clone(),
                        actions: on_action.clone(),
                    });
                let back_retriable = reply["type"] == "translation"
                    && model_ref
                        .as_deref()
                        .is_some_and(|r| self.models.iter().any(|model| model.reference == r));
                let previous_pdf = match previous {
                    Some(ChatMessage::User {
                        id,
                        attachment: Some(pdf),
                        ..
                    }) if pdf["mimeType"] == "application/pdf" => Some((id, pdf)),
                    _ => None,
                };
                let document_preview = previous_pdf
                    .filter(|_| reply["type"] == "document")
                    .zip(self.session.as_ref())
                    .map(
                        |((user_id, pdf), session)| crate::message::PdfPreviewSource {
                            location: pdf_location(Some(pdf), &session.id, user_id),
                            files: self.services.sessions.pdfs().clone(),
                            runtime: self.services.runtime.clone(),
                        },
                    );
                let state = MessageState {
                    document_name: previous_pdf.map(|(_, file)| {
                        file["name"]
                            .as_str()
                            .unwrap_or(ui_text!("workspace.reply.translated_document"))
                    }),
                    document_preview,
                    id,
                    scheme: self.scheme,
                    diff_shown: &diff_lookup,
                    speech,
                    style_mark: &style_mark_lookup,
                    learn_target,
                    back_open: self.back_open.contains(id.as_str()),
                    back_scroll: &self.chat_scroll,
                    back_busy: self.back_busy.contains(id.as_str()),
                    back_retriable,
                    arrived_at: self
                        .reply_arrival
                        .as_ref()
                        .filter(|(key, _)| key == id)
                        .map(|(_, started)| *started),
                    actions: on_action,
                    quiz: quiz_state,
                };
                let card =
                    crate::message::reply_message(id.clone(), reply, &palette, &state, window, cx);
                if reply["type"] == "document"
                    && let Some(location) = self.reply_location(id)
                    && let Some(save) = self.document_saves.get(&location)
                    && let HistorySave::Failed(error) = &save.state
                {
                    return card
                        .child(crate::message::error_card(&palette, error.clone()))
                        .into_any_element();
                }
                card.into_any_element()
            }
            ChatMessage::Assistant { .. } => div().into_any_element(),
        }
    }

    /// Dispatches a card action from a quiz, rewrite-diff toggle, speech, document, or retry control.
    fn card_action(
        &mut self,
        message_id: &str,
        action: CardAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            CardAction::QuizPick(index) => {
                if let Some(ui) = self.quiz_ui.get_mut(message_id) {
                    ui.picked = Some(index);
                    let focus = ui.focus.clone();
                    window.focus(&focus, cx);
                }
                cx.notify();
            }
            CardAction::QuizSubmit => self.quiz_submit(message_id, window, cx),
            CardAction::QuizHint => self.quiz_hint(message_id, window, cx),
            CardAction::QuizNext => self.dispatch(
                ui_text!("workspace.reply.card_action.label").into(),
                Some(LearnKind::Drill),
                window,
                cx,
            ),
            CardAction::ToggleDiff(card_index, show) => {
                self.diff_shown
                    .insert((message_id.to_owned(), card_index), show);
                cx.notify();
            }
            CardAction::ToggleBack => {
                if self.back_open.remove(message_id) {
                    cx.notify();
                    return;
                }
                let Some(reply) = self.find_reply(message_id) else {
                    return;
                };
                self.back_open.insert(message_id.to_owned());
                let has_back = reply["back"]
                    .as_str()
                    .is_some_and(|text| !text.trim().is_empty());
                if !has_back && !self.back_busy.contains(message_id) {
                    self.verify_back(message_id.to_owned(), reply, window, cx);
                }
                cx.notify();
            }
            CardAction::RetryBack => {
                let Some(reply) = self.find_reply(message_id) else {
                    return;
                };
                self.verify_back(message_id.to_owned(), reply, window, cx);
            }
            CardAction::Speak {
                slot_id,
                text,
                language,
            } => {
                let Some(lang_code) = speech_language_code(&language) else {
                    return;
                };
                let settings = self.settings.clone();
                self.speech.update(cx, |s, cx| {
                    s.toggle_speak(slot_id, text, lang_code, &settings, cx);
                });
            }
            CardAction::RetryMessage => {
                self.retry_message(message_id, window, cx);
            }
            CardAction::OpenProviders => {
                self.open_settings(SettingsSection::Providers, window, cx);
            }
            CardAction::QuoteAdjust(q) | CardAction::QuoteAsk(q) => {
                self.quote_message(Some(q), window, cx);
            }
            CardAction::OpenDocument { message_id } => {
                self.open_document_modal(&message_id, window, cx);
            }
        }
    }

    fn open_document_modal(
        &mut self,
        message_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = &self.session else {
            return;
        };
        let Some(pos) = session
            .messages
            .iter()
            .position(|m| matches!(m, ChatMessage::Assistant { id, .. } if id == message_id))
        else {
            return;
        };
        let ChatMessage::Assistant {
            reply: Some(reply), ..
        } = &session.messages[pos]
        else {
            return;
        };
        let location = ReplyLocation {
            session_id: session.id.clone(),
            message_id: message_id.to_owned(),
        };
        let doc_reply = self.document_saves.get(&location).map_or_else(
            || serde_json::from_value::<DocumentReply>(reply.clone()),
            |save| Ok((*save.latest).clone()),
        );
        let Ok(doc_reply) = doc_reply else {
            self.show_chat_error(
                ui_text!("workspace.reply.open_document_modal.pdf_translation_load_error"),
                cx,
            );
            return;
        };
        let Some((user_id, attachment)) =
            session.messages[..pos].iter().rev().find_map(|m| match m {
                ChatMessage::User { id, attachment, .. } => Some((id.clone(), attachment.as_ref())),
                _ => None,
            })
        else {
            self.show_chat_error(
                ui_text!("workspace.reply.open_document_modal.pdf_error"),
                cx,
            );
            return;
        };
        let mut input = turn_config::run_input(
            Mode::Translate,
            &self.settings,
            String::new(),
            &[],
            |mode| self.active_model(mode).cloned(),
        );
        let target = &mut input.mode_targets.translate;
        target.target_lang.clone_from(&doc_reply.target);
        let language = mumo_core::language::find_language(&doc_reply.target);
        target.target_lang_eng = language
            .map_or(doc_reply.target.as_str(), |language| language.english)
            .into();
        target.target_lang_code = language.map_or("", |language| language.code).into();
        let paths = self.services.paths.clone();
        let filename = attachment
            .and_then(|a| a["name"].as_str())
            .unwrap_or(ui_text!("workspace.reply.translated_document"))
            .to_owned();
        let pdf_loc = pdf_location(attachment, &session.id, &user_id);
        let request = self.session_request;
        let pdfs = self.services.sessions.pdfs().clone();
        let runtime = self.services.runtime.clone();
        let task = runtime.spawn_blocking(move || {
            let bytes = pdfs.load(&pdf_loc).map_err(|e| {
                ui_fmt!("workspace.reply.open_document_modal.pdf_load_error",
                    e = e
                )
            })?;
            let pdf = PdfDocument::open(bytes).map_err(|e| {
                ui_fmt!("workspace.reply.open_document_modal.pdf_error_2",
                    e = e
                )
            })?;
            Ok::<_, String>(Arc::new(pdf))
        });

        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update_in(cx, |this, window, cx| {
                if this.session_request != request || this.open_document.is_some() {
                    return;
                }
                match outcome {
                    Ok(pdf) => {
                        let palette = mode_palette(Mode::Translate, this.scheme);
                        let runtime = this.services.runtime.clone();
                        let doc_view = cx.new(|cx| {
                            let mut view = DocumentView::new(pdf, doc_reply, runtime, window, cx);
                            view.set_filename(filename, cx);
                            view.set_palette(palette, cx);
                            view.set_passage_model(paths, input);
                            if let Some(save) = this.document_saves.get(&location) {
                                view.set_history_save(Some(save.state.clone()), cx);
                            }
                            view
                        });
                        let save_loc = location.clone();
                        let sub = cx.subscribe_in(
                            &doc_view,
                            window,
                            move |this, view, event: &DocumentEvent, window, cx| match event {
                                DocumentEvent::Changed(updated) => {
                                    if let Some(next) = DocumentSave::queue(
                                        &mut this.document_saves,
                                        &save_loc,
                                        updated.clone(),
                                    ) {
                                        view.update(cx, |view, cx| {
                                            view.set_history_save(Some(HistorySave::Saving), cx);
                                        });
                                        this.write_document(save_loc.clone(), next, window, cx);
                                    }
                                }
                                DocumentEvent::Close => {
                                    this.close_open_document(window, cx);
                                    this.composer
                                        .update(cx, |composer, cx| composer.focus(window, cx));
                                    cx.notify();
                                }
                            },
                        );
                        this.open_document = Some((location, doc_view, sub));
                        cx.notify();
                    }
                    Err(err) => this.show_chat_error(err, cx),
                }
            });
        })
        .detach();
    }

    fn write_document(
        &mut self,
        location: ReplyLocation,
        snapshot: Rc<DocumentReply>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let runtime = self.services.runtime.clone();
        let store = self.services.sessions.clone();
        let updated_at = now_millis();
        cx.spawn_in(window, async move |this, cx| {
            let result =
                save_document_pages(&runtime, store, &location, updated_at, &snapshot).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(save) = this.document_saves.get_mut(&location) else {
                    return; // The conversation was deleted.
                };
                if let Some(next) = save.newer_than(&snapshot) {
                    this.write_document(location, next, window, cx);
                    return;
                }
                let current = this
                    .open_document
                    .as_ref()
                    .filter(|(loc, _, _)| loc == &location)
                    .map(|(_, view, _)| view.clone());
                match result {
                    Err(error) => {
                        save.state = HistorySave::Failed(history_save_error(&error));
                        if let Some(view) = current {
                            view.update(cx, |view, cx| {
                                view.set_history_save(Some(save.state.clone()), cx);
                            });
                        }
                        cx.notify();
                    }
                    Ok(pages) => {
                        this.document_saves.remove(&location);
                        if let Some(view) = current {
                            view.update(cx, |view, cx| view.set_history_save(None, cx));
                        }
                        this.finish_reply_save(
                            &location,
                            updated_at,
                            Ok(Some(pages)),
                            |reply, pages| reply["pages"] = pages,
                            window,
                            cx,
                        );
                    }
                }
            });
        })
        .detach();
    }

    fn find_reply(&self, message_id: &str) -> Option<Value> {
        self.session
            .as_ref()?
            .messages
            .iter()
            .find_map(|message| match message {
                ChatMessage::Assistant {
                    id,
                    reply: Some(reply),
                    ..
                } if id == message_id => Some(reply.clone()),
                _ => None,
            })
    }

    fn quiz_submit(&mut self, message_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reply) = self.find_reply(message_id) else {
            return;
        };
        let Ok(quiz) = serde_json::from_value::<Quiz>(reply) else {
            return;
        };
        if quiz.attempt.is_some() || quiz.superseded {
            return;
        }
        let response = match &quiz.question {
            QuizQuestion::Choice { .. } => {
                let Some(picked) = self.quiz_ui.get(message_id).and_then(|ui| ui.picked) else {
                    return;
                };
                QuizResponse::Choice(picked as i64)
            }
            QuizQuestion::Fill { .. } => {
                let Some(input) = self.quiz_ui.get(message_id).and_then(|ui| ui.input.clone())
                else {
                    return;
                };
                let text = input.read(cx).value().trim().to_owned();
                if text.is_empty() {
                    return;
                }
                QuizResponse::Text(text)
            }
        };
        self.answer_quiz(message_id, response, window, cx);
    }

    fn answer_quiz(
        &mut self,
        message_id: &str,
        response: QuizResponse,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(quiz) = self.pending_quiz(message_id) else {
            return;
        };
        let verdict = judge_quiz(&quiz.question, &response);
        if let Some(location) = self.reply_location(message_id) {
            self.patch_quiz(
                location,
                "attempt",
                json!(QuizAttempt { response, verdict }),
                window,
                cx,
            );
        }
        if let Some(ui) = self.quiz_ui.get_mut(message_id) {
            ui.picked = None;
        }
    }

    fn quiz_hint(&mut self, message_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(quiz) = self.pending_quiz(message_id)
            && quiz.hint.is_some()
            && !quiz.hint_shown
            && let Some(location) = self.reply_location(message_id)
        {
            self.patch_quiz(location, "hintShown", json!(true), window, cx);
        }
    }

    fn pending_quiz(&self, message_id: &str) -> Option<Quiz> {
        let quiz: Quiz = serde_json::from_value(self.find_reply(message_id)?).ok()?;
        (quiz.attempt.is_none() && !quiz.superseded).then_some(quiz)
    }

    fn reply_location(&self, message_id: &str) -> Option<ReplyLocation> {
        Some(ReplyLocation {
            session_id: self.session.as_ref()?.id.clone(),
            message_id: message_id.to_owned(),
        })
    }

    fn apply_reply_edit(
        &mut self,
        location: &ReplyLocation,
        updated_at: i64,
        edit: impl FnOnce(&mut Value),
    ) {
        if let Some(file) = self
            .session
            .as_mut()
            .filter(|file| file.id == location.session_id)
        {
            file.edit_reply(&location.message_id, updated_at, edit);
        }
    }

    fn patch_quiz(
        &mut self,
        location: ReplyLocation,
        field: &'static str,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let updated_at = now_millis();
        self.apply_reply_edit(&location, updated_at, |reply| reply[field] = value.clone());
        let runtime = self.services.runtime.clone();
        let store = self.services.sessions.clone();
        cx.spawn_in(window, async move |this, cx| {
            let saved = save_reply(
                &runtime,
                store,
                location.clone(),
                updated_at,
                move |reply| {
                    if field != "attempt" || reply[field].is_null() {
                        reply[field] = value;
                    }
                    reply[field].clone()
                },
            )
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_reply_save(
                    &location,
                    updated_at,
                    saved,
                    |reply, value| reply[field] = value,
                    window,
                    cx,
                );
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_reply_save<T>(
        &mut self,
        location: &ReplyLocation,
        updated_at: i64,
        saved: Result<Option<T>, String>,
        edit: impl FnOnce(&mut Value, T),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match saved {
            Ok(Some(value)) => {
                self.apply_reply_edit(location, updated_at, |reply| edit(reply, value));
                self.refresh_pending_session(&location.session_id, window, cx);
                self.reload_history(window, cx);
            }
            Ok(None) => {}
            Err(error) => self.record_chat_error(
                Some(location.session_id.clone()),
                history_save_error(&error),
            ),
        }
        cx.notify();
    }

    fn verify_back(
        &mut self,
        message_id: String,
        reply: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.back_busy.contains(&message_id) {
            return;
        }
        let Some(location) = self.reply_location(&message_id) else {
            return;
        };
        let model = self
            .session
            .as_ref()
            .and_then(|file| {
                file.messages.iter().find_map(|message| match message {
                    ChatMessage::Assistant { id, model_ref, .. } if id == &message_id => {
                        model_ref.as_deref()
                    }
                    _ => None,
                })
            })
            .and_then(|reference| {
                self.models
                    .iter()
                    .find(|model| model.reference == reference)
                    .cloned()
            });
        self.back_busy.insert(message_id.clone());
        cx.notify();

        let source_lang = reply["source"].as_str().unwrap_or(AUTO_SOURCE).to_owned();
        let target_lang = reply["target"].as_str().unwrap_or("日本語").to_owned();
        let detected = reply["detectedLanguage"]
            .as_str()
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        let back_language = if source_lang == AUTO_SOURCE {
            detected
                .as_deref()
                .filter(|name| !name.is_empty() && *name != AUTO_SOURCE)
                .unwrap_or("日本語")
        } else {
            source_lang.as_str()
        };
        let english = |name: &str| {
            find_language(name).map_or(name.to_owned(), |language| language.english.to_owned())
        };
        let input = model.map(|model| VerifyBackInput {
            explanation_language: mumo_core::harness::types::ExplanationLanguage::from_locale(
                crate::i18n::current_locale_id(),
            ),
            provider: model.target,
            source_text: self.back_source_text(&message_id, &reply),
            translation_text: reply["text"].as_str().unwrap_or_default().to_owned(),
            source_lang: source_lang.clone(),
            source_lang_eng: english(&source_lang),
            back_lang_code: find_language(back_language).map(|language| language.code.to_owned()),
            translation_lang_code: find_language(&target_lang)
                .map(|language| language.code.to_owned()),
            detected_language: detected.clone(),
            detected_language_eng: detected.as_ref().map(|name| english(name)),
        });
        let paths = self.services.paths.clone();
        let store = self.services.sessions.clone();
        let runtime = self.services.runtime.clone();
        let task = runtime.spawn(async move {
            match input {
                Some(input) => byok_verify_back(&paths, input).await,
                None => Err(ui_text!(
                    "workspace.reply.verify_back.translation_model_back_translation"
                )
                .into()),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result);
            let edit = move |reply: &mut Value| {
                if let Some(object) = reply.as_object_mut() {
                    match &outcome {
                        Ok(output) => {
                            object.insert("back".into(), json!(output.back));
                            object.remove("backError");
                            object.remove("check");
                            if let Some(check) = &output.check {
                                object.insert("check".into(), json!(check));
                            }
                        }
                        Err(error) => {
                            object.insert("backError".into(), json!(error));
                        }
                    }
                }
            };
            let updated_at = now_millis();
            let saved =
                save_reply(&runtime, store, location.clone(), updated_at, edit.clone()).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.back_busy.remove(&message_id);
                this.finish_reply_save(
                    &location,
                    updated_at,
                    saved,
                    |reply, ()| edit(reply),
                    window,
                    cx,
                );
            });
        })
        .detach();
    }

    fn back_source_text(&self, message_id: &str, reply: &Value) -> String {
        if let Some(text) = reply["sourceText"]
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            return text.to_owned();
        }
        if let Some(file) = self.session.as_ref() {
            let position = file.messages.iter().position(
                |message| matches!(message, ChatMessage::Assistant { id, .. } if id == message_id),
            );
            if let Some(position) = position {
                for message in file.messages[..position].iter().rev() {
                    if let ChatMessage::User { text, .. } = message {
                        return text.trim().to_owned();
                    }
                }
            }
        }
        reply["text"].as_str().unwrap_or_default().to_owned()
    }

    fn quote_message(
        &mut self,
        quote: Option<QuoteInput>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(quote) = &quote {
            self.mode = if quote.intent == "ask" {
                Mode::Talk
            } else {
                Mode::Translate
            };
            let (_, target) = turn_config::pair(&self.settings, self.mode);
            self.quote_origin_target = Some(target.to_owned());
        } else {
            self.quote_origin_target = None;
        }
        self.quote = quote;
        self.refresh_composer(window, cx);
        self.composer
            .update(cx, |composer, cx| composer.focus(window, cx));
    }
}

fn history_save_error(error: &str) -> String {
    ui_fmt!(
        "workspace.reply.finish_reply_save.history_save_error",
        error = error
    )
}

async fn save_document_pages(
    runtime: &tokio::runtime::Handle,
    store: SessionStore,
    location: &ReplyLocation,
    updated_at: i64,
    snapshot: &DocumentReply,
) -> Result<Value, String> {
    let pages = serde_json::to_value(&snapshot.pages).map_err(|error| error.to_string())?;
    save_reply(runtime, store, location.clone(), updated_at, move |reply| {
        if reply["type"] != "document" {
            return None;
        }
        reply["pages"] = pages;
        Some(reply["pages"].clone())
    })
    .await?
    .flatten()
    .ok_or_else(|| ui_text!("pdf.history_missing").to_owned())
}

async fn save_reply<T: Send + 'static>(
    runtime: &tokio::runtime::Handle,
    store: SessionStore,
    location: ReplyLocation,
    updated_at: i64,
    edit: impl FnOnce(&mut Value) -> T + Send + 'static,
) -> Result<Option<T>, String> {
    runtime
        .spawn_blocking(move || {
            store.edit_reply(&location.session_id, &location.message_id, updated_at, edit)
        })
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

fn make_quiz_input(
    id: &str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> (Entity<InputState>, Subscription) {
    let state = cx.new(|cx| {
        InputState::new(window, cx).placeholder(ui_text!("workspace.reply.make_quiz_input.input"))
    });
    let message_id = id.to_owned();
    let events = cx.subscribe_in(
        &state,
        window,
        move |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } if !input.read(cx).is_composing() => {
                this.quiz_submit(&message_id, window, cx)
            }
            _ => {}
        },
    );
    (state, events)
}

fn pdf_location(attachment: Option<&Value>, session_id: &str, user_id: &str) -> PdfLocation {
    attachment
        .and_then(|file| serde_json::from_value(file["storage"].clone()).ok())
        .unwrap_or_else(|| PdfLocation {
            session_id: session_id.to_owned(),
            message_id: user_id.to_owned(),
        })
}

#[cfg(test)]
mod tests;
