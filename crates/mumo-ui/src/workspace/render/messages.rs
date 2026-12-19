use super::*;

impl Workspace {
    pub(super) fn first_visible_message(&self, pending_scroll_target: Option<&str>) -> usize {
        self.session.as_ref().map_or(0, |session| {
            let base = session.messages.len().saturating_sub(self.chat_limit);
            if let Some(target_id) = pending_scroll_target
                && let Some(pos) = session
                    .messages
                    .iter()
                    .position(|msg| msg.id() == target_id)
            {
                base.min(pos)
            } else {
                base
            }
        })
    }

    pub(super) fn sync_visible_quizzes(
        &mut self,
        first: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let visible_quizzes: HashMap<_, _> = self
            .session
            .as_ref()
            .into_iter()
            .flat_map(|file| file.messages[first..].iter())
            .filter_map(|message| match message {
                ChatMessage::Assistant {
                    id,
                    reply: Some(reply),
                    ..
                } => reply.quiz().map(|quiz| (id.as_str(), quiz)),
                _ => None,
            })
            .collect();
        Self::sync_quiz_ui(&mut self.quiz_ui, visible_quizzes, window, cx);
    }

    pub(super) fn render_message_list(
        &self,
        first: usize,
        pending_scroll_target: Option<&str>,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = self.palette;
        let speech = self.speech.read(cx).controls(&self.settings);
        let style_marks = OnceCell::new();
        let render = MessageRenderContext {
            speech: &speech,
            style_marks: &style_marks,
            learn_target: crate::turn_config::pair(&self.settings, Mode::Learn).1,
        };
        let running = self
            .session
            .as_ref()
            .and_then(|file| self.jobs.get(&file.id));
        let retry = running.and_then(|job| job.retrying.as_ref().map(|id| (id, &job.stream)));
        let pending = self.session.as_ref().and_then(|file| {
            self.jobs
                .get(&file.id)
                .filter(|job| {
                    !file
                        .messages
                        .iter()
                        .any(|message| message.id() == job.user.id())
                })
                .map(|job| (&job.user, job.stream.clone()))
        });
        let errors = self.chat_errors.get(&self.chat_id());
        let chat_scroll = self.chat_scroll.clone();
        let messages = self
            .session
            .as_ref()
            .map_or(&[][..], |file| file.messages.as_slice());
        let workspace_weak = cx.weak_entity();

        let mut message_elements: Vec<AnyElement> = Vec::with_capacity(messages.len() - first + 2);
        let mut prev_mode = first
            .checked_sub(1)
            .and_then(|index| messages.get(index))
            .map(ChatMessage::mode);

        if first > 0 && self.chat_anchor.is_none() {
            let viewport = chat_scroll.clone();
            let workspace = workspace_weak.clone();
            let request = self.session_request;
            let limit = self.chat_limit;
            // Match the browser's top overscan so a page is loaded before the last visible row.
            message_elements.push(
                canvas(
                    move |bounds, window, cx| {
                        if bounds.origin.y + px(120.) >= viewport.bounds().top() {
                            let previous = (viewport.max_offset().y, viewport.offset().y);
                            window.defer(cx, move |_, cx| {
                                let _ = workspace.update(cx, |this, cx| {
                                    if this.session_request == request
                                        && this.chat_limit == limit
                                        && this.chat_anchor.is_none()
                                    {
                                        this.chat_anchor = Some(previous);
                                        this.chat_limit += CHAT_PAGE_SIZE;
                                        cx.notify();
                                    }
                                });
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size(px(1.))
                .into_any_element(),
            );
        }

        let mut errors = errors.into_iter().flatten().peekable();
        let mut append_errors = |elements: &mut Vec<AnyElement>, index: usize| {
            while let Some(error) = errors
                .next_if(|e| e.position.unwrap_or(messages.len()).min(messages.len()) <= index)
            {
                if error.position.is_some_and(|pos| pos < first) {
                    continue;
                }
                elements.push(crate::message::error_card(
                    &palette,
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(palette.destructive.rgb()))
                                .child(icon(I::WarningCircle, 16.)),
                        )
                        .child(div().flex_1().min_w_0().child(error.message.clone())),
                ));
            }
        };

        for (index, message) in messages.iter().enumerate().skip(first) {
            append_errors(&mut message_elements, index);
            if prev_mode != Some(message.mode()) {
                message_elements.push(mode_divider(
                    message.mode(),
                    prev_mode.is_some(),
                    self.scheme,
                ));
                prev_mode = Some(message.mode());
            }
            if let Some((id, stream)) = retry
                && message.id() == id
            {
                message_elements.push(stream.clone().into_any_element());
                continue;
            }
            let previous = index.checked_sub(1).and_then(|index| messages.get(index));
            let next = messages.get(index + 1);
            let msg_el = self.message(
                message,
                (index, [previous, next]),
                &render,
                workspace_weak.clone(),
                window,
                cx,
            );
            if pending_scroll_target == Some(message.id()) {
                let viewport = chat_scroll.clone();
                let workspace = workspace_weak.clone();
                let target_id = message.id().to_owned();
                message_elements.push(
                    div()
                        .relative()
                        .w_full()
                        .child(msg_el)
                        .child(
                            canvas(
                                move |bounds, window, cx| {
                                    let max = viewport.max_offset().y;
                                    let offset = viewport.offset();
                                    let target_top =
                                        bounds.origin.y - viewport.bounds().top() - offset.y;
                                    let desired_y =
                                        -(target_top - px(24.)).clamp(px(0.), max.max(px(0.)));
                                    let workspace = workspace.clone();
                                    let target_id = target_id.clone();
                                    let viewport = viewport.clone();
                                    window.defer(cx, move |window, cx| {
                                        viewport.set_offset(gpui_kit::point(offset.x, desired_y));
                                        let _ = workspace.update(cx, |this, _| {
                                            if this.pending_scroll_message.as_deref()
                                                == Some(target_id.as_str())
                                            {
                                                this.pending_scroll_message = None;
                                            }
                                        });
                                        window.refresh();
                                    });
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size(px(1.)),
                        )
                        .into_any_element(),
                );
            } else {
                message_elements.push(msg_el);
            }
        }
        append_errors(&mut message_elements, messages.len());

        if let Some((pending_user, stream)) = pending {
            if prev_mode != Some(pending_user.mode()) {
                message_elements.push(mode_divider(
                    pending_user.mode(),
                    prev_mode.is_some(),
                    self.scheme,
                ));
            }
            let arrival = crate::motion::entrance(
                running.map(|job| job.started_at),
                now,
                Duration::ZERO,
                Duration::from_millis(150),
                EASE_OUT,
                window,
                cx,
            );
            message_elements.push(
                div()
                    .relative()
                    .top(px(8. * (1. - arrival)))
                    .opacity(arrival)
                    .child(self.message(
                        pending_user,
                        (messages.len(), [None, None]),
                        &render,
                        workspace_weak,
                        window,
                        cx,
                    ))
                    .into_any_element(),
            );
            message_elements.push(stream.into_any_element());
        }

        message_elements
    }
}
