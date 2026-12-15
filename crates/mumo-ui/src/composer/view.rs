use super::*;

impl Composer {
    fn quote_row(&self, cx: &Context<Self>) -> AnyElement {
        let palette = &self.display.palette;
        let shown = self
            .display
            .quote_text
            .as_deref()
            .unwrap_or(&self.last_quote_preview)
            .to_owned();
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
                .text_size(px(13.))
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
                        ui_text!("composer.adjustment.cancel"),
                        ButtonSize::IconSm,
                        palette,
                    )
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::ClearQuote))),
                    "clear-quote-tip",
                    ui_text!("composer.adjustment.cancel"),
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
        let show_pickers = !self.display.quote_hidden_pickers;
        let weak = cx.weak_entity();
        let mode_settings_label =
            ui_fmt!("composer.controls.settings", mode_label(self.display.mode));
        let max_editor_h = f32::from(window.viewport_size().height) * 0.40;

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
        let send_hover: gpui_kit::Hsla = rgb(palette.primary_hover.rgb()).into();
        let send_actionable = can_send
            || (!self.display.busy
                && !self.display.reading_attachment
                && self.display.setup_state != ComposerSetupState::Ready
                && self.has_sendable_content(cx));
        let send_btn = gpui_kit::base::Button::new("submit")
            .h(px(40.))
            .min_w(px(40.))
            .when(is_pdf, |b| b.px(px(12.)).font_weight(FontWeight::MEDIUM))
            .text_size(px(14.))
            .flex()
            .justify_center()
            .items_center()
            .rounded_full()
            .flex_shrink_0()
            .accessibility_label(send_label)
            .bg(rgb(palette.primary.rgb()))
            .text_color(rgb(palette.primary_foreground.rgb()))
            .disabled(!send_actionable)
            .when(!can_send, |b| b.opacity(0.50))
            .when(send_actionable, |b| {
                b.cursor_pointer().hover(move |s| s.bg(send_hover))
            })
            .when_else(
                is_pdf,
                |b| b.child(ui_text!("composer.controls.translation")),
                |b| b.child(icon(I::ArrowUp, 16.)),
            )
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
        } else if self.display.submit_on_enter {
            with_tooltip_shortcut(
                div().id("send-enter-wrap").child(send_btn),
                "send-enter-tip",
                send_label,
                &["Enter"],
                palette,
            )
            .into_any_element()
        } else {
            with_tooltip_shortcut(
                div().id("send-ctrl-wrap").child(send_btn),
                "send-ctrl-tip",
                send_label,
                &["Ctrl", "Enter"],
                palette,
            )
            .into_any_element()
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

        let card = div()
            .relative()
            .flex()
            .flex_col()
            .rounded(px(28.))
            .border_1()
            .border_color(rgb(palette.input.rgb()))
            .bg(rgb(palette.content.rgb()))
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
                        .text_size(px(14.))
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
                let scroll = self.draft_scroll.clone();
                body.child(
                    div()
                        .relative()
                        .w_full()
                        .max_h(px(max_editor_h))
                        .child(
                            div()
                                .id("composer-textarea-scroll")
                                .w_full()
                                .max_h(px(max_editor_h))
                                .overflow_y_scroll()
                                .smooth_scroll(&scroll)
                                .child(
                                    div()
                                        .w_full()
                                        .px(px(20.))
                                        .pt(px(16.))
                                        .pb(px(4.))
                                        .text_size(px(14.))
                                        .line_height(px(21.))
                                        .child(Textarea::new(&self.draft)),
                                ),
                        )
                        .child(Scrollbar::vertical(&scroll)),
                )
            })
            .child(controls);

        div()
            .id("composer-root")
            .relative()
            .w_full()
            .max_w(px(768.))
            .px(px(16.))
            .pb(px(16.))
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
