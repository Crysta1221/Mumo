use super::*;
use crate::components::dialog::confirm_delete_dialog;

impl SettingsView {
    pub(in super::super) fn speech_editor_subpage(
        &self,
        speech_ctrl: &Entity<SpeechController>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let Some(st) = &self.speech_state else {
            return div().into_any_element();
        };
        let Some(ed) = &st.editor else {
            return div().into_any_element();
        };
        let meta = speech_ctrl.read(cx).engine_meta(&ed.initial.kind);
        let hint = meta.and_then(|m| m.hint.as_deref());
        let address_kind = meta.and_then(|m| m.address.as_deref());
        let has_auth = meta.is_some_and(|m| m.api_key_required.is_some());
        let busy = ed.saving;

        let mut body: Vec<AnyElement> = vec![
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field_label(
                    ui_text!("settings.speech.open_speech_editor.connection"),
                    &p,
                ))
                .child(input_shell(&p, Input::new(&ed.name_input)))
                .into_any_element(),
        ];

        if let Some(hint) = hint {
            body.push(
                div()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(SharedString::from(hint.to_owned()))
                    .into_any_element(),
            );
        }

        if address_kind.is_some() {
            body.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(field_label(
                        ui_text!("settings.speech.speech_editor_subpage.url"),
                        &p,
                    ))
                    .child(input_shell(&p, Input::new(&ed.url_input)))
                    .into_any_element(),
            );
        }

        if has_auth {
            body.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label(ui_text!("settings.speech.open_speech_editor.model"), &p))
                            .child(input_shell(&p, Input::new(&ed.model_input))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(field_label(ui_text!("settings.speech.open_speech_editor.api_key"), &p))
                                    .when(ed.key_saved && !ed.forget_key, |row| {
                                        row.child(
                                            mumo_button(
                                                "speech-forget-key",
                                                ButtonVariant::Ghost,
                                                ButtonSize::Xs,
                                                &p,
                                            )
                                            .disabled(busy)
                                            .child(ui_text!("settings.speech.speech_editor_subpage.save_key_delete"))
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    if let Some(st) = &mut this.speech_state
                                                        && let Some(editor) = &mut st.editor
                                                    {
                                                        editor.forget_key = true;
                                                        cx.notify();
                                                    }
                                                }),
                                            ),
                                        )
                                    }),
                            )
                            .child(ed.key_input.render("speech-key-reveal", busy, &p, cx))
                            .when(ed.key_saved && !ed.forget_key, |col| {
                                col.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.muted_foreground.rgb()))
                                        .child(ui_text!("settings.speech.speech_editor_subpage.key_input_required")),
                                )
                            }),
                    )
                    .into_any_element(),
            );
        }

        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(back_button(
                "speech-ed-back",
                busy,
                &p,
                cx.listener(|this, _, _, cx| {
                    if let Some(st) = &mut this.speech_state {
                        st.editor = None;
                        cx.notify();
                    }
                }),
            ))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(SharedString::from(ed.initial.name.clone())),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(8.))
            .when(ed.existing, |row| {
                row.child(
                    mumo_button(
                        "speech-ed-delete",
                        ButtonVariant::Destructive,
                        ButtonSize::Default,
                        &p,
                    )
                    .disabled(busy)
                    .child(ui_text!("common.delete"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(st) = &mut this.speech_state
                            && let Some(editor) = &mut st.editor
                        {
                            editor.confirm_delete = true;
                            cx.notify();
                        }
                    })),
                )
            })
            .child(div().flex_1())
            .child(
                mumo_button(
                    "speech-ed-cancel",
                    ButtonVariant::Ghost,
                    ButtonSize::Default,
                    &p,
                )
                .disabled(busy)
                .child(ui_text!("common.cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(st) = &mut this.speech_state {
                        st.editor = None;
                        cx.notify();
                    }
                })),
            )
            .child(
                mumo_button(
                    "speech-ed-save",
                    ButtonVariant::Default,
                    ButtonSize::Default,
                    &p,
                )
                .disabled(busy)
                .child(if ed.saving {
                    ui_text!("settings.speech.speech_editor_subpage.label_4")
                } else {
                    ui_text!("common.save")
                })
                .on_click(cx.listener(|this, _, window, cx| this.save_speech_editor(window, cx))),
            )
            .into_any_element();

        let subpage = settings_subpage(
            "speech-conn-subpage",
            header,
            &ed.scroll,
            body,
            Some(footer),
        );

        subpage.into_any_element()
    }

    pub(in crate::settings) fn speech_confirmation(
        &self,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self.speech_state.as_ref()?.editor.as_ref()?;
        if !editor.confirm_delete {
            return None;
        }
        let confirm_name = &editor.initial.name;
        let busy = editor.saving;
        let p = self.palette;
        let scheme = self.scheme;
        Some(confirm_delete_dialog(
            "speech-conn-delete-confirm",
            true,
            ui_text!("settings.speech.speech_confirmation.connection_delete"),
            ui_fmt!(
                "settings.speech.speech_confirmation.delete_language_voice",
                confirm_name = confirm_name
            ),
            ui_text!("common.delete"),
            busy,
            &p,
            scheme,
            cx.listener(|this, _, _, cx| {
                if let Some(st) = &mut this.speech_state
                    && let Some(editor) = &mut st.editor
                {
                    editor.confirm_delete = false;
                    cx.notify();
                }
            }),
            cx.listener(|this, _, _, cx| this.delete_speech_editor(cx)),
        ))
    }
}
