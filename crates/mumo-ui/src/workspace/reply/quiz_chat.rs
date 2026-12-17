mod view;

use super::{ReplyLocation, Workspace};
use crate::{
    composer::{chat_draft, submit_key},
    message::StreamView,
    motion::{PresenceState, Transition},
    turn_config,
};
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, Focusable as _, Pixels, ScrollHandle,
    Subscription, Window,
    base::{
        TextSelection, TextSelectionScopeId,
        input::{InputEvent, TextareaState},
    },
};
use mumo_core::{
    harness::{
        stream::TurnEvent,
        turn::byok_run_turn,
        types::{ConversationTurnInput, HarnessReplyOutput, LearnKind, ModeId, QuoteInput},
    },
    storage::{
        Mode, Reply,
        reply::{QuizEdit, QuizExchange},
    },
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

pub(in crate::workspace) struct QuizChat {
    open: bool,
    maximized: bool,
    presence: PresenceState,
    expansion: Transition<1>,
    location: ReplyLocation,
    focus: FocusHandle,
    selection_scope: TextSelectionScopeId,
    draft: Entity<TextareaState>,
    _events: Subscription,
    draft_scroll: ScrollHandle,
    enter_to_send: bool,
    scroll: ScrollHandle,
    scroll_extent: Rc<Cell<Pixels>>,
    panel_size: Option<(f32, f32)>,
    turns: Vec<QuizExchange>,
    pending: Option<Pending>,
    error: Option<String>,
    arrived_at: Option<Instant>,
}

struct Pending {
    question: String,
    stream: Entity<StreamView>,
    task: tokio::task::AbortHandle,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl QuizChat {
    fn title(&self) -> String {
        quiz_chat_title(
            &self.turns,
            self.pending
                .as_ref()
                .map(|pending| pending.question.as_str()),
        )
    }

    pub(in crate::workspace) fn composing(&self, cx: &Context<Workspace>) -> bool {
        self.draft.read(cx).is_composing()
    }
}

impl Workspace {
    pub(super) fn open_quiz_chat(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(location) = self.reply_location(id) else {
            return;
        };
        let Some(reply) = self.find_reply(id).and_then(Reply::quiz) else {
            return;
        };
        if reply.decoded().is_none_or(|quiz| quiz.attempt.is_none()) {
            return;
        }
        let turns = reply.discussion();
        let enter_to_send = self.settings.enter_to_send;
        let field = cx.new(|cx| {
            chat_draft(
                ui_text!("messages.quiz.placeholder"),
                enter_to_send,
                window,
                cx,
            )
        });
        let events = cx.subscribe_in(
            &field,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { secondary, shift }
                    if submit_key(this.settings.enter_to_send, *secondary, *shift)
                        && !input.read(cx).is_composing() =>
                {
                    this.ask_quiz(window, cx)
                }
                _ => {}
            },
        );
        field.focus_handle(cx).focus(window, cx);
        let selection_scope = TextSelectionScopeId::new();
        TextSelection::activate_scope(selection_scope, window, cx);
        let scroll = ScrollHandle::new();
        scroll.scroll_to_bottom();
        self.quiz_chat = Some(QuizChat {
            open: true,
            maximized: false,
            presence: PresenceState::new(false),
            expansion: Transition::new([0.]),
            location,
            focus: cx.focus_handle(),
            selection_scope,
            draft: field,
            _events: events,
            draft_scroll: ScrollHandle::new(),
            enter_to_send,
            scroll,
            scroll_extent: Rc::new(Cell::new(gpui_kit::px(0.))),
            panel_size: None,
            turns,
            pending: None,
            error: None,
            arrived_at: None,
        });
        cx.notify();
    }

    pub(in crate::workspace) fn close_quiz_chat(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(chat) = self.quiz_chat.as_mut() {
            chat.open = false;
            chat.pending = None;
            TextSelection::activate_scope(TextSelectionScopeId::default(), window, cx);
            if let Some(ui) = self.quiz_ui.get(&chat.location.message_id) {
                window.focus(&ui.focus, cx);
            } else {
                self.composer
                    .update(cx, |composer, cx| composer.focus(window, cx));
            }
            cx.notify();
        }
    }

    fn ask_quiz(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.quiz_chat.as_ref() else {
            return;
        };
        let field = chat.draft.clone();
        let question = field.read(cx).value().trim().to_owned();
        if !chat.open || question.is_empty() || chat.pending.is_some() || chat.composing(cx) {
            return;
        }
        let Some(quiz) = self
            .find_reply(&chat.location.message_id)
            .and_then(Reply::quiz)
            .and_then(|r| r.decoded())
        else {
            return;
        };
        let mut input =
            turn_config::run_input(Mode::Learn, &self.settings, question.clone(), &[], |mode| {
                self.active_model(mode).cloned()
            });
        input.auto_mode = false;
        input.quiz_discussion_title = chat.turns.is_empty();
        input.mode_targets.learn.learn_kind = Some(LearnKind::Explain);
        input.quote = Some(QuoteInput {
            text: format!("{}\n{}", quiz.history_text(), quiz.explain),
            intent: "ask".into(),
            style: None,
            style_instruction: None,
            target: None,
        });
        for exchange in &chat.turns {
            for (role, text) in [
                ("user", &exchange.question),
                ("assistant", &exchange.answer),
            ] {
                input.history.push(ConversationTurnInput {
                    role: role.into(),
                    mode: ModeId::Learn,
                    text: text.clone(),
                });
            }
        }
        let paths = self.services.paths.clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let task = self
            .services
            .runtime
            .spawn(async move { byok_run_turn(&paths, input, tx).await });
        let order = crate::message::transcript_order(2 + chat.turns.len() * 2);
        let stream = cx.new(|_| StreamView::new(self.scheme, Mode::Talk, None, None, order));
        let chat = self.quiz_chat.as_mut().unwrap();
        chat.pending = Some(Pending {
            question: question.clone(),
            stream: stream.clone(),
            task: task.abort_handle(),
        });
        chat.error = None;
        chat.scroll.scroll_to_bottom();
        field.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            while let Some(first) = rx.recv().await {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let mut delta = String::new();
                let events =
                    std::iter::once(first).chain(std::iter::from_fn(|| rx.try_recv().ok()));
                for event in events {
                    if let TurnEvent::Delta { text } = event {
                        delta.push_str(&text);
                    }
                }
                let _ = this.update_in(cx, |this, _, cx| {
                    if let Some(chat) = this.quiz_chat.as_mut().filter(|c| c.draft == field)
                        && chat.pending.is_some()
                    {
                        stream.update(cx, |stream, cx| stream.update_output(&delta, None, cx));
                        if !delta.is_empty() {
                            chat.scroll.scroll_to_bottom();
                            cx.notify();
                        }
                    }
                });
            }
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // A reopened discussion has its own input and request lifetime.
                let Some(chat) = this
                    .quiz_chat
                    .as_mut()
                    .filter(|c| c.open && c.draft == field)
                else {
                    return;
                };
                chat.pending = None;
                chat.scroll.scroll_to_bottom();
                let answer = match result.map(|outcome| outcome.map(|output| output.reply)) {
                    Ok(Ok(HarnessReplyOutput::Answer {
                        markdown,
                        discussion_title,
                    })) if !markdown.trim().is_empty() => Ok((markdown, discussion_title)),
                    Ok(Err(error)) => {
                        Err(mumo_core::byok::types::ByokErrorKind::strip_prefix(&error).to_owned())
                    }
                    _ => Err(ui_text!("messages.quiz.failed").to_owned()),
                };
                match answer {
                    Ok((answer, title)) => {
                        chat.arrived_at = Some(Instant::now());
                        chat.turns.push(QuizExchange {
                            question,
                            answer,
                            title,
                        });
                        cx.notify();
                        let location = chat.location.clone();
                        let edit = QuizEdit::Discussion(chat.turns.clone());
                        this.patch_quiz(location, edit, window, cx);
                    }
                    Err(error) => {
                        chat.error = Some(error);
                        // Keep anything typed while the previous answer was generating.
                        if field.read(cx).value().is_empty() {
                            field.update(cx, |state, cx| state.set_value(question, window, cx));
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

fn quiz_chat_title(turns: &[QuizExchange], pending: Option<&str>) -> String {
    if let Some(title) = turns.first().and_then(|turn| turn.title.as_deref()) {
        return title.to_owned();
    }
    let question = turns
        .iter()
        .map(|turn| turn.question.as_str())
        .find(|question| !question.trim().is_empty())
        .or(pending)
        .unwrap_or_default();
    crate::workspace::turn::conversation_title(question, ui_text!("messages.quiz.discussion"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_uses_first_question_before_and_after_the_answer() {
        assert_eq!(
            quiz_chat_title(&[], None),
            ui_text!("messages.quiz.discussion")
        );
        assert_eq!(
            quiz_chat_title(&[], Some("\n  since と for の違いは？\n例文もください")),
            "since と for の違いは？"
        );
        let turns = [
            QuizExchange {
                question: "since と for の違いは？".into(),
                answer: "First answer".into(),
                title: None,
            },
            QuizExchange {
                question: "例文もください".into(),
                answer: "Second answer".into(),
                title: None,
            },
        ];
        assert_eq!(
            quiz_chat_title(&turns, Some("次の質問")),
            "since と for の違いは？"
        );
        assert_eq!(quiz_chat_title(&turns, None), "since と for の違いは？");
    }

    #[test]
    fn title_shortens_long_questions_without_splitting_graphemes() {
        let emoji = "👩‍💻";
        let question = emoji.repeat(43);
        assert_eq!(
            quiz_chat_title(&[], Some(&question)),
            format!("{}…", emoji.repeat(42))
        );
    }
}
