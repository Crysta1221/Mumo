use super::*;
use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};

impl SettingsView {
    pub(in super::super) fn provider_editor_subpage(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let scheme = self.scheme;
        let Some(ed) = &self.providers.editor else {
            return div().into_any_element();
        };

        let editing_id = ed.editing_id.as_deref();
        let saved_provider = ed.saved_provider.as_deref();

        let busy = ed.busy || editing_id.is_some_and(|id| self.providers.testing.contains(id));

        let mut body: Vec<AnyElement> = Vec::new();

        if let Some(provider) = saved_provider
            && (ed.options.auth_mode != AuthMode::OAuth || ed.oauth_status.connected)
        {
            let pid = provider.id.clone();
            body.push(
                group_row(&p, false)
                    .px(px(0.))
                    .min_h(px(32.))
                    .py(px(0.))
                    .child(row_copy(
                        ui_text!("settings.providers.form.enabled"),
                        None,
                        &p,
                    ))
                    .child(
                        mumo_switch("provider-ed-enabled", provider.enabled, &p, scheme)
                            .disabled(busy)
                            .accessibility_label(ui_fmt!(
                                "settings.providers.form.toggle_accessible_name",
                                crate::turn_config::provider_display_name(provider)
                            ))
                            .on_toggle(cx.listener(move |this, &next, _, cx| {
                                this.toggle_provider_enabled(&pid, next, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }

        let is_chatgpt_oauth = ed.options.is_chatgpt_oauth(ed.is_gateway);

        if is_chatgpt_oauth {
            // ChatGPT OAuth: show ONLY the official-style login button / connected account status
            // and usage link (no connection name, Base URL, auth mode, or custom headers).
            body.push(
                self.provider_oauth_field(ed, busy, &p, cx)
                    .into_any_element(),
            );
            if let Some(provider) = saved_provider
                && ed.oauth_status.connected
            {
                body.push(self.provider_models_card(provider, ed, busy, &p, scheme, cx));
            }
        } else {
            let protocol_label = ui_text!("settings.providers.fields.protocol");
            let identity_col =
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .grid()
                            .grid_cols(if ed.is_gateway { 2 } else { 1 })
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(field_label(
                                        ui_text!("settings.providers.fields.display_name"),
                                        &p,
                                    ))
                                    .child(
                                        self.validation
                                            .decorate(
                                                input_shell(&p, Input::new(&ed.name_input)),
                                                &ed.name_input,
                                                &p,
                                            )
                                            .when(busy, |d| d.opacity(0.55)),
                                    ),
                            )
                            .when(ed.is_gateway, |row| {
                                row.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.))
                                        .child(field_label(protocol_label, &p))
                                        .child(
                                            mumo_select(
                                                "provider-gw-kind",
                                                GATEWAY_KINDS
                                                    .iter()
                                                    .map(|(kind, label)| {
                                                        SelectOption::new(kind.id(), label())
                                                    })
                                                    .collect(),
                                                ed.kind.id(),
                                                &p,
                                                scheme,
                                            )
                                            .w_full(true)
                                            .disabled(busy)
                                            .accessibility_label(protocol_label)
                                            .on_change(cx.listener(|this, key, _, cx| {
                                                if let Some((kind, _)) = GATEWAY_KINDS
                                                    .iter()
                                                    .find(|(kind, _)| kind.id() == *key)
                                                    && let Some(editor) = &mut this.providers.editor
                                                {
                                                    editor.kind = *kind;
                                                    cx.notify();
                                                }
                                            })),
                                        ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label(
                                if ed.is_gateway {
                                    ui_text!("settings.providers.form.gateway_url")
                                } else {
                                    ui_text!("settings.providers.form.url")
                                },
                                &p,
                            ))
                            .child(
                                self.validation
                                    .decorate(
                                        input_shell(&p, Input::new(&ed.url_input)),
                                        &ed.url_input,
                                        &p,
                                    )
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                    );

            let adv_open = ed.advanced_open;
            let mut auth_col = div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .pt(px(20.))
                .border_t_1()
                .border_color(surface_border(&p));

            let key_field = ed
                .options
                .shows_key()
                .then(|| self.provider_key_field(ed, busy, &p, cx));
            if ed.is_gateway {
                let (auth_fields, connection_fields) =
                    Self::provider_extra_fields(ed, busy, p, scheme, cx);
                auth_col = auth_col
                    .child(auth_fields)
                    .children(key_field)
                    .child(connection_fields);
            } else {
                let editor = cx.entity().downgrade();
                let advanced = crate::components::reveal::reveal_lazy(
                    "provider-adv-reveal",
                    adv_open,
                    move |_, cx| {
                        editor
                            .update(cx, |this, cx| {
                                let Some(ed) = &this.providers.editor else {
                                    return div().into_any_element();
                                };
                                let (auth_fields, connection_fields) =
                                    Self::provider_extra_fields(ed, busy, p, scheme, cx);
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(16.))
                                    .child(auth_fields)
                                    .child(connection_fields)
                                    .into_any_element()
                            })
                            .unwrap_or_else(|_| div().into_any_element())
                    },
                );
                auth_col = auth_col.children(key_field).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .items_start()
                        .child(
                            mumo_button(
                                "provider-adv-toggle",
                                ButtonVariant::Ghost,
                                ButtonSize::Default,
                                &p,
                            )
                            .child(icon(
                                if adv_open {
                                    I::CaretDown
                                } else {
                                    I::CaretRight
                                },
                                13.,
                            ))
                            .text_label(ui_text!("settings.providers.form.auth_header_settings"))
                            .disclosure(
                                adv_open,
                                busy,
                                cx.listener(|this, _, _, cx| {
                                    if let Some(editor) = &mut this.providers.editor {
                                        editor.advanced_open = !editor.advanced_open;
                                        cx.notify();
                                    }
                                }),
                            ),
                        )
                        .child(advanced),
                );
            }

            body.push(identity_col.into_any_element());
            body.push(auth_col.into_any_element());

            if let Some(provider) = saved_provider {
                body.push(self.provider_models_card(provider, ed, busy, &p, scheme, cx));
            }
        }

        let header_name = ed.name_input.read(cx).value();
        let header_name = header_name.trim();
        let header_name =
            if is_chatgpt_oauth && matches!(header_name, "ChatGPT" | "ChatGPT (OAuth)") {
                ui_text!("settings.providers.chatgpt_subscription")
            } else if header_name.is_empty() {
                &ed.preset_name
            } else {
                header_name
            };
        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .w_full()
            .child(back_button(
                "provider-ed-back",
                busy,
                &p,
                cx.listener(|this, _, window, cx| this.back(window, cx)),
            ))
            .child(logo_tile(&ed.logo_id, ed.kind, &p))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_role(TextRole::InteractiveItem)
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(SharedString::from(header_name.to_owned())),
                    )
                    .when(header_name != kind_label(ed.kind), |header| {
                        header.child(
                            div()
                                .text_role(TextRole::Helper)
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(kind_label(ed.kind)),
                        )
                    }),
            )
            .into_any_element();

        let footer: Option<AnyElement> = if is_chatgpt_oauth {
            ed.editing_id.is_some().then(|| {
                div()
                    .flex()
                    .items_center()
                    .justify_start()
                    .w_full()
                    .child(
                        mumo_button(
                            "provider-ed-delete",
                            ButtonVariant::Destructive,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(busy)
                        .child(icon(I::Trash, 16.))
                        .text_label(ui_text!("settings.providers.form.delete_provider"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(editor) = &mut this.providers.editor {
                                editor.confirm_delete_provider = true;
                                cx.notify();
                            }
                        })),
                    )
                    .into_any_element()
            })
        } else {
            Some(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .flex_wrap()
                    .w_full()
                    .gap(px(8.))
                    .when(ed.editing_id.is_some(), |row| {
                        row.child(
                            mumo_button(
                                "provider-ed-delete",
                                ButtonVariant::Destructive,
                                ButtonSize::Default,
                                &p,
                            )
                            .disabled(busy)
                            .child(icon(I::Trash, 16.))
                            .text_label(ui_text!("settings.providers.form.delete_provider"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(editor) = &mut this.providers.editor {
                                    editor.confirm_delete_provider = true;
                                    cx.notify();
                                }
                            })),
                        )
                    })
                    .when(ed.editing_id.is_some(), |footer| {
                        footer.child(div().flex_1())
                    })
                    .child(
                        mumo_button(
                            "provider-ed-test",
                            ButtonVariant::Outline,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(busy)
                        .text_label(ui_text!("settings.providers.form.connection"))
                        .on_click(
                            cx.listener(|this, _, window, cx| {
                                this.test_provider_editor(window, cx)
                            }),
                        ),
                    )
                    .child(
                        mumo_button(
                            "provider-ed-save",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(busy)
                        .text_label(if busy {
                            ui_text!("settings.providers.form.working")
                        } else {
                            ui_text!("common.save")
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_provider_editor(window, cx);
                        })),
                    )
                    .into_any_element(),
            )
        };

        let subpage = settings_subpage(
            "provider-editor-subpage",
            header,
            &ed.scroll,
            body,
            footer,
            Some(self.field_toast(cx)),
        );
        let _ = window;
        subpage.into_any_element()
    }
}
