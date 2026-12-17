use crate::typography::{TextRole, TextRoleExt};

use super::*;

fn show_input_pickers(mode: Mode, question_quote: bool) -> bool {
    mode != Mode::Talk && !question_quote
}

impl Composer {
    fn quote_row(&self, cx: &Context<Self>) -> AnyElement {
        let palette = &self.display.palette;
        let shown = self
            .display
            .quote_text
            .as_deref()
            .unwrap_or(&self.last_quote_preview)
            .to_owned();
        let clear_label = if self.display.quote_hidden_pickers {
            ui_text!("composer.adjustment.clear_question_quote")
        } else {
            ui_text!("composer.adjustment.cancel")
        };
        let row = div().pb(px(8.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(4.))
                .pr(px(4.))
                .pl(px(14.))
                .rounded(px(18.))
                .bg(rgba_alpha(palette.secondary, 0.70))
                .text_role(TextRole::Secondary)
                .text_color(rgb(palette.muted_foreground.rgb()))
                .child(icon(I::ArrowBendUpLeft, 16.))
                .child(with_tooltip(
                    div()
                        .id("composer-quote-text")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(shown.clone())),
                    "composer-quote-tip",
                    shown,
                    palette,
                ))
                .child(with_tooltip(
                    mumo_icon_button(
                        "clear-quote",
                        I::X,
                        clear_label,
                        ButtonSize::IconSm,
                        palette,
                    )
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::ClearQuote))),
                    "clear-quote-tip",
                    clear_label,
                    palette,
                )),
        );
        reveal(
            "composer-quote-reveal",
            self.display.quote_text.is_some(),
            row,
        )
        .timing(PresenceTiming::new(200, EASE_OUT))
        .into_any_element()
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = &self.display.palette;
        let can_send = self.can_send(cx);
        let file = self.display.attachment.clone();
        let is_pdf =
            self.display.mode == Mode::Translate && file.as_ref().is_some_and(|(_, pdf)| *pdf);
        let show_pickers = show_input_pickers(self.display.mode, self.display.quote_hidden_pickers);
        let weak = cx.weak_entity();
        let mode_settings_label =
            ui_fmt!("composer.controls.settings", mode_label(self.display.mode));

        let attach_btn = self.attach_control(cx);

        let settings_btn = with_tooltip(
            mumo_icon_button(
                "mode-settings",
                I::SlidersHorizontal,
                mode_settings_label.clone(),
                ButtonSize::Icon,
                palette,
            )
            .text_color(rgb(palette.muted_foreground.rgb()))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(ComposerEvent::Settings);
                cx.stop_propagation();
            })),
            "mode-settings-tip",
            mode_settings_label,
            palette,
        );

        let send_label = if is_pdf {
            ui_text!("composer.controls.translation")
        } else if self.display.mode == Mode::Translate {
            ui_text!("common.translate")
        } else {
            ui_text!("composer.controls.send")
        };
        let send_actionable = can_send
            || (!self.display.busy
                && !self.display.reading_attachment
                && self.display.setup_state != ComposerSetupState::Ready
                && self.has_sendable_content(cx));
        let send_btn = send_button(send_label, is_pdf, can_send, send_actionable, palette)
            .on_click(cx.listener(|this, _, _, cx| {
                this.send(cx);
                cx.stop_propagation();
            }));

        let submit_el: AnyElement = if self.display.adjustment_blocked {
            with_tooltip(
                div().id("send-blocked-wrap").child(send_btn),
                "send-blocked-tip",
                ui_text!("composer.controls.translation_model_error"),
                palette,
            )
            .into_any_element()
        } else if self.display.setup_state != ComposerSetupState::Ready {
            let tip = match &self.display.setup_state {
                ComposerSetupState::NoProvider => ui_text!("composer.setup.no_provider_tip"),
                ComposerSetupState::ModelUnselected => ui_text!("composer.setup.choose_model_tip"),
                ComposerSetupState::ReauthRequired { .. } => ui_text!("composer.setup.reauth_tip"),
                ComposerSetupState::ModeNeedsCompatibleModel => {
                    ui_text!("composer.setup.add_compatible_model")
                }
                ComposerSetupState::Ready => send_label,
            };
            with_tooltip(
                div().id("send-setup-wrap").child(send_btn),
                "send-setup-tip",
                tip,
                palette,
            )
            .into_any_element()
        } else {
            send_shortcut(send_btn, send_label, self.display.submit_on_enter, palette)
        };

        let model_control: AnyElement = match &self.display.setup_state {
            ComposerSetupState::NoProvider => mumo_button(
                "composer-setup-add-provider",
                ButtonVariant::Default,
                ButtonSize::Sm,
                palette,
            )
            .h(px(36.))
            .px(px(14.))
            .child(icon(I::Plug, 15.))
            .child(ui_text!("composer.setup.add_provider"))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(ComposerEvent::AddProvider);
                cx.stop_propagation();
            }))
            .into_any_element(),
            ComposerSetupState::ModelUnselected => {
                if self.display.choices[PickerKind::Model as usize].is_empty() {
                    mumo_button(
                        "composer-setup-choose-model",
                        ButtonVariant::Default,
                        ButtonSize::Sm,
                        palette,
                    )
                    .h(px(36.))
                    .px(px(14.))
                    .child(icon(I::SlidersHorizontal, 15.))
                    .child(ui_text!("composer.setup.choose_model"))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(ComposerEvent::Models);
                        cx.stop_propagation();
                    }))
                    .into_any_element()
                } else {
                    self.picker(PickerKind::Model, cx)
                }
            }
            ComposerSetupState::ReauthRequired { provider_id } => {
                let pid = provider_id.clone();
                with_tooltip(
                    mumo_button(
                        "composer-setup-reauth",
                        ButtonVariant::Default,
                        ButtonSize::Sm,
                        palette,
                    )
                    .h(px(36.))
                    .px(px(14.))
                    .child(icon(I::ArrowClockwise, 15.))
                    .child(ui_text!("composer.setup.reauth"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ComposerEvent::Reauth(pid.clone()));
                        cx.stop_propagation();
                    })),
                    "composer-setup-reauth-tip",
                    ui_text!("composer.setup.reauth_tip"),
                    palette,
                )
                .into_any_element()
            }
            ComposerSetupState::ModeNeedsCompatibleModel => mumo_button(
                "composer-setup-add-compatible",
                ButtonVariant::Outline,
                ButtonSize::Sm,
                palette,
            )
            .h(px(36.))
            .px(px(14.))
            .child(icon(I::Plug, 15.))
            .child(ui_text!("composer.setup.add_compatible_model"))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(ComposerEvent::AddProvider);
                cx.stop_propagation();
            }))
            .into_any_element(),
            ComposerSetupState::Ready => self.picker(PickerKind::Model, cx),
        };

        let usage_btn = self.display.active_is_chatgpt_oauth.then(|| {
            with_tooltip(
                mumo_icon_button(
                    "composer-chatgpt-usage",
                    I::ArrowSquareOut,
                    ui_text!("composer.setup.usage_link"),
                    ButtonSize::IconSm,
                    palette,
                )
                .text_color(rgb(palette.muted_foreground.rgb()))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(ComposerEvent::OpenChatGptUsage);
                    cx.stop_propagation();
                })),
                "composer-chatgpt-usage-tip",
                ui_text!("composer.setup.usage_link_tip"),
                palette,
            )
        });

        let controls = div()
            .id("composer-controls")
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .items_center()
            .px(px(12.))
            .pb(px(12.))
            .pt(px(4.))
            .on_click(cx.listener(|this, _, window, cx| {
                this.focus(window, cx);
            }))
            .child(attach_btn)
            .child(settings_btn)
            .child(self.tabs(window, cx))
            .child(div().flex_1())
            .children(usage_btn)
            .child(model_control)
            .child(submit_el);

        let card = composer_card(palette)
            .when(show_pickers, |body| body.child(self.sheet_bar(window, cx)))
            .when_some(file, |body, (name, is_pdf_file)| {
                let dismiss_label = if is_pdf_file {
                    ui_text!("composer.controls.attachment_file")
                } else {
                    ui_text!("composer.controls.attachment_image")
                };
                body.child(
                    div()
                        .self_start()
                        .mx(px(20.))
                        .mt(px(12.))
                        .max_w(gpui_kit::relative(0.9))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(14.))
                        .bg(rgb(palette.muted.rgb()))
                        .py(px(4.))
                        .pr(px(4.))
                        .pl(px(12.))
                        .text_role(TextRole::Control)
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(palette.foreground.rgb()))
                                .child(icon(if is_pdf_file { I::FilePdf } else { I::Image }, 16.)),
                        )
                        .child(div().min_w_0().truncate().child(name))
                        .child(
                            mumo_icon_button(
                                "remove-attachment",
                                I::X,
                                dismiss_label,
                                ButtonSize::IconXs,
                                palette,
                            )
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(ComposerEvent::ClearAttachment);
                            })),
                        ),
                )
            })
            .when(!is_pdf, |body| {
                body.child(chat_editor(
                    &self.draft,
                    &self.draft_scroll,
                    f32::from(window.viewport_size().height),
                ))
            })
            .child(controls);

        div()
            .id("composer-root")
            .relative()
            .w_full()
            .max_w(px(super::MAX_WIDTH))
            .px(px(super::GUTTER))
            .pb(px(super::GUTTER))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .capture_key_down(cx.listener(|_, key: &KeyDownEvent, window, cx| {
                if key.keystroke.key == "v"
                    && (key.keystroke.modifiers.control || key.keystroke.modifiers.platform)
                    && !key.keystroke.modifiers.alt
                    && !key.keystroke.modifiers.shift
                    && let Some(item) = cx.read_from_clipboard()
                {
                    let mut image = None;
                    let mut paths = None;
                    for entry in item.into_entries() {
                        match entry {
                            gpui_kit::ClipboardEntry::Image(img) if image.is_none() => {
                                image = Some(img);
                            }
                            gpui_kit::ClipboardEntry::ExternalPaths(ext) if paths.is_none() => {
                                paths = Some(ext);
                            }
                            _ => {}
                        }
                    }
                    if let Some(img) = image {
                        cx.emit(ComposerEvent::PasteClipboardImage(img));
                        window.prevent_default();
                        cx.stop_propagation();
                    } else if let Some(ext) = paths {
                        cx.emit(ComposerEvent::PasteClipboardPaths(ext));
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }
            }))
            .on_key_down(cx.listener(move |this, key: &KeyDownEvent, window, cx| {
                if is_pdf
                    && key.keystroke.modifiers.control
                    && !key.keystroke.modifiers.alt
                    && !key.keystroke.modifiers.shift
                    && key.keystroke.key == "enter"
                {
                    this.send(cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(self.quote_row(cx))
            .child(card)
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let next_narrow = f32::from(bounds.size.width) - 32. <= NARROW_COL_PX;
                        let _ = weak.update(cx, |this, cx| {
                            if this.narrow != next_narrow {
                                this.narrow = next_narrow;
                                cx.notify();
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_omits_picker_row_without_changing_translation_or_learning() {
        assert!(!show_input_pickers(Mode::Talk, false));
        assert!(!show_input_pickers(Mode::Talk, true));
        assert!(show_input_pickers(Mode::Translate, false));
        assert!(show_input_pickers(Mode::Learn, false));
        assert!(!show_input_pickers(Mode::Translate, true));
        assert!(!show_input_pickers(Mode::Learn, true));
    }
}
