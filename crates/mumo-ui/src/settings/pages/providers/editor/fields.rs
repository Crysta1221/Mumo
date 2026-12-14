use super::*;

impl SettingsView {
    pub(super) fn provider_oauth_field(
        &self,
        ed: &ProviderEditorState,
        busy: bool,
        p: &mumo_core::theme::ThemePalette,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let connected = ed.oauth_status.connected;
        let weak_err = cx.entity().downgrade();

        if !connected {
            return div().child(render_chatgpt_sign_in_button(
                "provider-oauth-signin",
                false,
                ed.oauth_signing_in,
                busy,
                p,
                cx.listener(|this, _, window, cx| {
                    this.start_provider_oauth(window, cx);
                }),
            ));
        }

        let status_text =
            if let Some(email) = ed.oauth_status.email.as_deref().filter(|e| !e.is_empty()) {
                ui_fmt!("settings.providers.oauth.connected_as", email = email)
            } else {
                ui_text!("settings.providers.oauth.connected").to_owned()
            };
        let retry_pid = ed.editing_id.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                group_surface(p).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .p(px(16.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(13.))
                                .text_color(rgb(p.primary.rgb()))
                                .line_height(px(20.))
                                .child(icon(I::CheckCircle, 16.).flex_shrink_0().mt(px(2.)))
                                .child(div().min_w_0().child(SharedString::from(status_text))),
                        )
                        .when(ed.models_fetch_failed, |card| {
                            card.child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child(ui_text!("settings.providers.oauth.fetch_retry_hint")),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(px(8.))
                                .when_some(
                                    ed.models_fetch_failed.then_some(retry_pid).flatten(),
                                    |row, pid| {
                                        row.child(
                                            mumo_button(
                                                "provider-oauth-retry-models",
                                                ButtonVariant::Default,
                                                ButtonSize::Default,
                                                p,
                                            )
                                            .disabled(busy)
                                            .child(icon(I::ArrowsClockwise, 14.))
                                            .child(ui_text!(
                                                "settings.providers.preset_choices.retry_models"
                                            ))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.refresh_provider(&pid, cx);
                                                }),
                                            ),
                                        )
                                    },
                                )
                                .child(render_chatgpt_sign_in_button(
                                    "provider-oauth-signin",
                                    true,
                                    ed.oauth_signing_in,
                                    busy,
                                    p,
                                    cx.listener(|this, _, window, cx| {
                                        this.start_provider_oauth(window, cx);
                                    }),
                                ))
                                .child(
                                    mumo_button(
                                        "provider-oauth-signout",
                                        ButtonVariant::Ghost,
                                        ButtonSize::Default,
                                        p,
                                    )
                                    .disabled(busy)
                                    .child(ui_text!("settings.providers.oauth.sign_out"))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.sign_out_provider_oauth(cx);
                                        },
                                    )),
                                ),
                        ),
                ),
            )
            .child(render_chatgpt_usage_banner(
                "settings-oauth",
                ed.usage_limit_reached,
                p,
                move |msg, _, cx| {
                    let _ = weak_err.update(cx, |this, cx| this.error(msg, cx));
                },
            ))
    }

    pub(super) fn provider_key_field(
        &self,
        ed: &ProviderEditorState,
        busy: bool,
        p: &mumo_core::theme::ThemePalette,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let show_input = !ed.key_saved || ed.key_editing;
        let field = if show_input {
            ed.key_input.render("provider-key-reveal", busy, p, cx)
        } else {
            input_shell(
                p,
                div()
                    .min_h(px(20.))
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child("••••••••••"),
            )
            .opacity(0.65)
        };
        let guide = show_input
            .then(|| api_key_guide(ed.kind, &ed.logo_id))
            .flatten();
        let weak_err = cx.entity().downgrade();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when_some(guide, |col, guide| {
                col.child(render_api_key_guide(
                    "settings-provider",
                    guide,
                    ed.key_guide_open,
                    busy,
                    p,
                    cx.listener(|this, _, _, cx| {
                        if let Some(ed) = &mut this.providers.editor {
                            ed.key_guide_open = !ed.key_guide_open;
                            cx.notify();
                        }
                    }),
                    move |msg, _, cx| {
                        let _ = weak_err.update(cx, |this, cx| this.error(msg, cx));
                    },
                ))
            })
            .child(field_label(
                if requires_api_key(ed.kind, ed.options.auth_mode) {
                    ui_text!("settings.providers.provider_editor_subpage.api_key")
                } else {
                    ui_text!("settings.providers.provider_editor_subpage.api_key_optional")
                },
                p,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(field))
                    .when(ed.key_editing, |row| {
                        row.child(
                            mumo_button(
                                "provider-cancel-key-edit",
                                ButtonVariant::Ghost,
                                ButtonSize::Default,
                                p,
                            )
                            .disabled(busy)
                            .child(ui_text!("common.cancel"))
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    if let Some(ed) = &mut this.providers.editor {
                                        ed.reset_key_input(window, cx);
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                    })
                    .when(!show_input, |row| {
                        row.child(
                            mumo_icon_button(
                                "provider-edit-key",
                                I::PencilSimple,
                                ui_text!("settings.providers.provider_editor_subpage.edit_key"),
                                ButtonSize::Icon,
                                p,
                            )
                            .disabled(busy)
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.edit_provider_key(window, cx);
                                },
                            )),
                        )
                        .child(
                            mumo_button(
                                "provider-del-key-btn",
                                ButtonVariant::Destructive,
                                ButtonSize::Icon,
                                p,
                            )
                            .accessibility_label(ui_text!(
                                "settings.providers.provider_editor_subpage.save_key_delete"
                            ))
                            .child(icon(I::Trash, 16.))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(ed) = &mut this.providers.editor {
                                    ed.confirm_delete_key = true;
                                    cx.notify();
                                }
                            })),
                        )
                    }),
            )
    }

    pub(super) fn provider_extra_fields(
        ed: &ProviderEditorState,
        busy: bool,
        p: mumo_core::theme::ThemePalette,
        scheme: mumo_core::theme::ColorScheme,
        cx: &mut Context<Self>,
    ) -> (gpui_kit::Div, gpui_kit::Div) {
        ed.options.render(
            div().flex().flex_col().gap(px(16.)),
            busy,
            p,
            scheme,
            |this| this.providers.editor.as_mut().map(|ed| &mut ed.options),
            cx,
        )
    }
}
