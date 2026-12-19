//! Conversation selection and history persistence.

use gpui_kit::{Context, Window};
use mumo_core::storage::{ChatMessage, SessionIndex};

use super::super::{CHAT_PAGE_SIZE, Workspace};

impl Workspace {
    pub(in crate::workspace) fn apply_saved_history(
        &mut self,
        index: SessionIndex,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.services.sessions.is_current_index(&index) {
            self.reload_history(window, cx);
            return;
        }
        // An in-flight load may have read the old index before this save.
        self.history_request = self.history_request.wrapping_add(1);
        self.sessions = index.entries;
        self.history_loaded = true;
        self.maybe_signal_ready(window, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn reload_history(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.history_request = self.history_request.wrapping_add(1);
        let request = self.history_request;
        let task = self.services.preload_history.take().unwrap_or_else(|| {
            let store = self.services.sessions.clone();
            self.services
                .runtime
                .spawn_blocking(move || store.load_index())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.history_request != request {
                    return;
                }
                match result {
                    Ok(Ok(index)) => {
                        this.sessions = index.entries;
                    }
                    Ok(Err(error)) => this.show_error(
                        ui_fmt!("workspace.history.list.history_load_error", error = error),
                        cx,
                    ),
                    Err(error) => this.show_error(error.to_string(), cx),
                }
                this.history_loaded = true;
                this.maybe_signal_ready(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn new_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.speech.update(cx, |s, cx| s.stop(cx));
        self.close_open_document(window, cx);
        self.session_request = self.session_request.wrapping_add(1);
        self.loading = None;
        self.chat_errors.remove(&None);
        self.close_quiz_chat(window, cx);
        self.quiz_chat = None;
        self.session = None;
        self.quiz_ui.clear();
        self.session_needs_creation = false;
        self.model_override = None;
        self.quote = None;
        self.quote_origin_target = None;
        self.clear_attachment();
        self.toast = None;
        self.diff_shown.clear();
        self.back_open.clear();
        self.reply_arrival = None;
        self.reset_chat_scroll();
        self.composer
            .update(cx, |composer, cx| composer.focus(window, cx));
        self.refresh_composer(window, cx);
    }

    fn reset_chat_scroll(&mut self) {
        self.chat_scroll = Default::default();
        self.chat_limit = CHAT_PAGE_SIZE;
        self.chat_extent = Default::default();
        self.chat_anchor = None;
        self.pending_scroll_message = None;
    }

    pub(in crate::workspace) fn pick_session(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pick_session_at_message(id, None, window, cx);
    }

    pub(in crate::workspace) fn pick_session_at_message(
        &mut self,
        id: String,
        target_message_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_dialog(window, cx);
        self.close_quiz_chat(window, cx);
        if self.session.as_ref().is_some_and(|file| file.id == id) {
            if let Some(message_id) = target_message_id {
                let required_limit = self.session.as_ref().and_then(|file| {
                    chat_limit_for_message(&file.messages, &message_id, self.chat_limit)
                });
                self.close_open_document(window, cx);
                if let Some(required_limit) = required_limit {
                    self.chat_limit = required_limit;
                }
                self.chat_anchor = None;
                self.pending_scroll_message = Some(message_id);
                cx.notify();
            }
            return;
        }
        self.speech.update(cx, |s, cx| s.stop(cx));
        self.close_open_document(window, cx);
        if let Some(session) = self.sessions.iter().find(|session| session.id == id) {
            self.mode = session.mode;
        }
        self.load_session(id, target_message_id, window, cx);
        self.refresh_composer(window, cx);
    }

    fn load_session(
        &mut self,
        id: String,
        target_message_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_request = self.session_request.wrapping_add(1);
        let request = self.session_request;
        self.close_quiz_chat(window, cx);
        self.quiz_chat = None;
        self.loading = Some(id.clone());
        let store = self.services.sessions.clone();
        let task = self
            .services
            .runtime
            .spawn_blocking(move || store.load(&id).map_err(|error| error.to_string()));
        cx.spawn_in(window, async move |this, cx| {
            let result = task
                .await
                .map_err(|err| err.to_string())
                .and_then(|result| result);
            let _ = this.update_in(cx, |this, window, cx| {
                if this.session_request != request {
                    return;
                }
                this.loading = None;
                match result {
                    Ok(file) => {
                        let required_limit = target_message_id.as_deref().and_then(|message_id| {
                            chat_limit_for_message(&file.messages, message_id, CHAT_PAGE_SIZE)
                        });
                        let pending_target = required_limit.and_then(|_| target_message_id.clone());
                        this.chat_errors.remove(&None);
                        if let Some(errors) = this.chat_errors.get_mut(&Some(file.id.clone())) {
                            for error in errors {
                                error.position.get_or_insert(file.messages.len());
                            }
                        }
                        this.session = Some(file);
                        this.quiz_ui.clear();
                        this.session_needs_creation = false;
                        this.model_override = None;
                        this.quote = None;
                        this.quote_origin_target = None;
                        this.clear_attachment();
                        this.toast = None;
                        this.diff_shown.clear();
                        this.back_open.clear();
                        this.reply_arrival = None;
                        this.reset_chat_scroll();
                        if let (Some(limit), Some(message_id)) = (required_limit, pending_target) {
                            this.chat_limit = limit;
                            this.pending_scroll_message = Some(message_id);
                        } else {
                            this.chat_scroll.scroll_to_bottom();
                        }
                        if this.dialog.is_none()
                            && this.open_document.is_none()
                            && this.open_text.is_none()
                            && !this
                                .settings_view
                                .as_ref()
                                .is_some_and(|view| view.read(cx).is_open())
                        {
                            this.composer
                                .update(cx, |composer, cx| composer.focus(window, cx));
                        }
                    }
                    Err(error) => {
                        this.new_session(window, cx);
                        this.show_error(
                            ui_fmt!("workspace.history.session.history_error", error = error),
                            cx,
                        );
                        return;
                    }
                }
                this.refresh_composer(window, cx);
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn refresh_pending_session(
        &mut self,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loading.as_deref() == Some(session_id) {
            self.load_session(session_id.to_owned(), None, window, cx);
        }
    }

    pub(super) fn rename_session(
        &mut self,
        id: String,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = value.trim().to_owned();
        if title.is_empty() || self.jobs.contains_key(&id) {
            return;
        }
        let store = self.services.sessions.clone();
        let pending_id = id.clone();
        let pending_title = title.clone();
        let task = self
            .services
            .runtime
            .spawn_blocking(move || store.rename(&pending_id, &pending_title));
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(true)) => {
                        if let Some(file) = this.session.as_mut().filter(|file| file.id == id) {
                            file.title = title;
                        }
                        this.reload_history(window, cx);
                    }
                    Ok(Ok(false)) => {}
                    Ok(Err(error)) => this.show_error(error.to_string(), cx),
                    Err(error) => this.show_error(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn delete_session(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.jobs.contains_key(&id) {
            return;
        }
        let store = self.services.sessions.clone();
        let pending_id = id.clone();
        let task = self
            .services
            .runtime
            .spawn_blocking(move || store.delete(&pending_id));
        self.close_dialog(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(())) => {
                        this.chat_errors.remove(&Some(id.clone()));
                        this.document_saves.retain(|loc, _| loc.session_id != id);
                        if this.session.as_ref().is_some_and(|file| file.id == id)
                            || this.loading.as_ref() == Some(&id)
                        {
                            this.new_session(window, cx);
                        }
                        this.reload_history(window, cx);
                    }
                    Ok(Err(error)) => this.show_error(error.to_string(), cx),
                    Err(error) => this.show_error(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// Computes the minimum `chat_limit` required to render `target_message_id` inside `messages`.
/// Returns `None` if the message does not exist in `messages`.
pub(super) fn chat_limit_for_message(
    messages: &[ChatMessage],
    target_message_id: &str,
    current_limit: usize,
) -> Option<usize> {
    let index = messages
        .iter()
        .position(|message| message.id() == target_message_id)?;
    let needed = messages.len().saturating_sub(index);
    Some(current_limit.max(needed))
}
