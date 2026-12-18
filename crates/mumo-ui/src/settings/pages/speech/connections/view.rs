use super::*;
use crate::components::button::ButtonLabelExt as _;
use crate::components::{dialog::confirm_delete_dialog, input::ApiKeyAction};
use crate::typography::{TextRole, TextRoleExt};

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
        let hint = (ed.initial.kind == Engine::Gemini.id())
            .then(|| ui_text!("settings.speech.engine.gemini_hint"));
        let address_kind = meta.and_then(|m| m.address);
        let has_auth = meta.is_some_and(|m| m.api_key.is_some());
        let busy = ed.busy();
        let model_choice = meta.map_or(ModelChoice::None, |m| m.model_choice);

        let mut body: Vec<AnyElement> = vec![
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field_label(
                    ui_text!("settings.speech.fields.connection"),
                    &p,
                ))
                .child(self.validation.decorate(
                    input_shell(&p, Input::new(&ed.name_input)),
                    &ed.name_input,
                    &p,
                ))
                .into_any_element(),
        ];

        if let Some(hint) = hint {
            body.push(
                div()
                    .text_role(TextRole::Helper)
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
                    .child(field_label(ui_text!("settings.speech.fields.base_url"), &p))
                    .child(self.validation.decorate(
                        input_shell(&p, Input::new(&ed.url_input)),
                        &ed.url_input,
                        &p,
                    ))
                    .into_any_element(),
            );
        }

        if model_choice == ModelChoice::Manual {
            body.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(field_label(ui_text!("settings.speech.fields.model"), &p))
                    .child(self.validation.decorate(
                        input_shell(&p, Input::new(&ed.model_input)),
                        &ed.model_input,
                        &p,
                    ))
                    .into_any_element(),
            );
        }

        if has_auth {
            let label = if meta.is_some_and(|meta| meta.api_key.is_some_and(|rule| rule.required)) {
                ui_text!("settings.providers.form.api_key")
            } else {
                ui_text!("settings.providers.form.api_key_optional")
            };
            body.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(field_label(label, &p))
                    .child(ed.key_input.api_key_row(
                        crate::components::input::ApiKeyState {
                            saved: ed.key_saved,
                            editing: ed.original_key.is_some(),
                            invalid: self.validation.matches(ed.key_input.field()),
                        },
                        busy,
                        &p,
                        cx,
                        |this, action, window, cx| {
                            let Some(editor) = this
                                .speech_state
                                .as_mut()
                                .and_then(|state| state.editor.as_mut())
                                .filter(|ed| ed.key_saved && !ed.busy())
                            else {
                                return;
                            };
                            match action {
                                ApiKeyAction::Edit => this.edit_speech_key(window, cx),
                                ApiKeyAction::Cancel => {
                                    editor.original_key = None;
                                    editor.key_input.clear(window, cx);
                                }
                                ApiKeyAction::Delete => {
                                    editor.confirm_delete = Some(SpeechDeletion::Key);
                                }
                            }
                            cx.notify();
                        },
                    ))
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
                cx.listener(|this, _, window, cx| this.back(window, cx)),
            ))
            .child(
                div()
                    .text_role(TextRole::InteractiveItem)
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
                    .text_label(ui_text!("common.delete"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(st) = &mut this.speech_state
                            && let Some(editor) = &mut st.editor
                        {
                            editor.confirm_delete = Some(SpeechDeletion::Connection);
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
                .text_label(ui_text!("common.cancel"))
                .on_click(cx.listener(|this, _, window, cx| this.back(window, cx))),
            )
            .child(
                mumo_button(
                    "speech-ed-save",
                    ButtonVariant::Default,
                    ButtonSize::Default,
                    &p,
                )
                .disabled(busy)
                .text_label(ui_text!("common.save"))
                .on_click(cx.listener(|this, _, window, cx| this.save_speech_editor(window, cx))),
            )
            .into_any_element();

        let subpage = settings_subpage(
            "speech-conn-subpage",
            header,
            &ed.scroll,
            body,
            Some(footer),
            Some(self.field_toast(cx)),
        );

        subpage.into_any_element()
    }

    pub(in crate::settings) fn speech_confirmation(
        &self,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self.speech_state.as_ref()?.editor.as_ref()?;
        let deletion = editor.confirm_delete?;
        let (id, title, description) = match deletion {
            SpeechDeletion::Key => (
                "speech-key-delete-confirm",
                ui_text!("settings.providers.confirmations.api_key_delete"),
                ui_text!("settings.providers.confirmations.delete_key_description").to_owned(),
            ),
            SpeechDeletion::Connection => (
                "speech-conn-delete-confirm",
                ui_text!("settings.speech.speech_confirmation.connection_delete"),
                ui_fmt!(
                    "settings.speech.speech_confirmation.delete_language_voice",
                    confirm_name = editor.initial.name
                ),
            ),
        };
        let busy = editor.saving;
        let p = self.palette;
        let scheme = self.scheme;
        Some(confirm_delete_dialog(
            id,
            true,
            title,
            description,
            ui_text!("common.delete"),
            busy,
            &p,
            scheme,
            cx.listener(|this, _, _, cx| {
                if let Some(st) = &mut this.speech_state
                    && let Some(editor) = &mut st.editor
                {
                    editor.confirm_delete = None;
                    cx.notify();
                }
            }),
            cx.listener(move |this, _, _, cx| match deletion {
                SpeechDeletion::Key => this.delete_speech_key(cx),
                SpeechDeletion::Connection => this.delete_speech_editor(cx),
            }),
        ))
    }
}
