use super::*;

impl OnboardingView {
    pub(in super::super) fn render_providers(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let scheme = self.scheme;

        if let Some(local) = &self.local_setup {
            return self.render_local_setup(local, window, cx);
        }

        if let Some(ed) = &self.editor {
            let busy = ed.is_busy();

            if ed.is_chatgpt_oauth() {
                let connected = ed.oauth_status.connected;
                let weak_err = cx.entity().downgrade();
                let mut col = div().flex().flex_col().gap(px(14.)).w_full();

                if !connected {
                    col = col.child(div().pt(px(4.)).child(render_chatgpt_sign_in_button(
                        "ob-provider-oauth-signin",
                        false,
                        ed.oauth_signing_in,
                        busy,
                        &p,
                        cx.listener(|this, _, window, cx| {
                            this.start_onboarding_oauth(window, cx);
                        }),
                    )));
                    return col.into_any_element();
                }

                let status_text = if let Some(email) =
                    ed.oauth_status.email.as_deref().filter(|e| !e.is_empty())
                {
                    ui_fmt!("settings.providers.oauth.connected_as", email = email)
                } else {
                    ui_text!("settings.providers.oauth.connected").to_owned()
                };

                col = col
                    .child(
                        group_surface(&p).child(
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
                                        .child(
                                            div().min_w_0().child(SharedString::from(status_text)),
                                        ),
                                )
                                .when(ed.models_fetch_failed, |card| {
                                    card.child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(17.))
                                            .text_color(rgb(p.muted_foreground.rgb()))
                                            .child(ui_text!("onboarding.providers.retry_hint")),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .flex_wrap()
                                        .gap(px(8.))
                                        .child(render_chatgpt_sign_in_button(
                                            "ob-provider-oauth-resignin",
                                            true,
                                            ed.oauth_signing_in,
                                            busy,
                                            &p,
                                            cx.listener(|this, _, window, cx| {
                                                this.start_onboarding_oauth(window, cx);
                                            }),
                                        ))
                                        .child(
                                            mumo_button(
                                                "ob-provider-oauth-signout",
                                                ButtonVariant::Ghost,
                                                ButtonSize::Default,
                                                &p,
                                            )
                                            .disabled(busy)
                                            .child(ui_text!("settings.providers.oauth.sign_out"))
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.sign_out_onboarding_oauth(cx);
                                                }),
                                            ),
                                        ),
                                ),
                        ),
                    )
                    .child(render_chatgpt_usage_banner(
                        "ob-oauth",
                        ed.usage_limit_reached,
                        &p,
                        move |msg, _, cx| {
                            let _ = weak_err.update(cx, |this, cx| this.show_error(msg, cx));
                        },
                    ));

                return col.into_any_element();
            }

            let test_label = if ed.testing {
                ui_text!("onboarding.providers.testing")
            } else {
                ui_text!("onboarding.providers.test_connection")
            };
            let test_card = group_surface(&p).child(
                group_row(&p, false)
                    .child(icon(I::Plug, 16.).flex_shrink_0())
                    .child(row_copy(
                        ui_text!("onboarding.providers.test_hint"),
                        None,
                        &p,
                    ))
                    .child(
                        mumo_button(
                            "ob-provider-test",
                            ButtonVariant::Outline,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(busy)
                        .accessibility_label(test_label)
                        .focus_visible(move |button| button.border_color(rgb(p.ring.rgb())))
                        .child(test_label)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.test_onboarding_provider(cx);
                        })),
                    ),
            );

            let hint = if ed.can_retry_fetch() {
                Some(if ed.key_saved {
                    ui_text!("onboarding.providers.key_saved_retry_hint")
                } else {
                    ui_text!("onboarding.providers.retry_hint")
                })
            } else if ed.is_gateway {
                Some(ui_text!("onboarding.providers.gateway_hint"))
            } else if ed.is_local_server() {
                Some(ui_text!("onboarding.providers.local_server_hint"))
            } else {
                requires_api_key(ed.kind, ed.options.auth_mode)
                    .then(|| ui_text!("onboarding.providers.api_key_hint"))
            };
            let mut form =
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .w_full()
                    .when_some(hint, |form, hint| {
                        form.child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(17.))
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(hint),
                        )
                    });

            // Custom Gateway: show full custom connection fields upfront.
            if ed.is_gateway {
                let identity_col = div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(field_label(
                                        ui_text!(
                                            "settings.providers.open_provider_editor.connection"
                                        ),
                                        &p,
                                    ))
                                    .child(
                                        input_shell(&p, Input::new(&ed.name_input))
                                            .when(busy, |d| d.opacity(0.55)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(field_label(
                                        ui_text!(
                                            "settings.providers.provider_editor_subpage.field_label"
                                        ),
                                        &p,
                                    ))
                                    .child(
                                        mumo_select(
                                            "ob-provider-gw-kind",
                                            GATEWAY_KINDS
                                                .iter()
                                                .map(|(k, label)| {
                                                    SelectOption::new(kind_key(*k), label())
                                                })
                                                .collect(),
                                            kind_key(ed.kind),
                                            &p,
                                            scheme,
                                        )
                                        .w_full(true)
                                        .disabled(busy)
                                        .on_change(
                                            cx.listener(|this, key, _, cx| {
                                                if let Some((kind, _)) = GATEWAY_KINDS
                                                    .iter()
                                                    .find(|(k, _)| kind_key(*k) == *key)
                                                    && let Some(ed) = &mut this.editor
                                                {
                                                    ed.kind = *kind;
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label(
                                ui_text!("settings.providers.provider_editor_subpage.gateway_url"),
                                &p,
                            ))
                            .child(
                                input_shell(&p, Input::new(&ed.url_input))
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                    );

                let (auth_fields, connection_fields) =
                    Self::render_extra_fields(ed, busy, false, false, p, scheme, cx);
                let key_field = ed
                    .options
                    .shows_key(false)
                    .then(|| Self::render_key_input_field(ed, busy, &p, cx));
                return form
                    .child(identity_col)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .pt(px(16.))
                            .border_t_1()
                            .border_color(surface_border(&p))
                            .child(auth_fields)
                            .children(key_field)
                            .child(connection_fields),
                    )
                    .child(test_card)
                    .into_any_element();
            }

            // Standard API-key or local-server presets: guide ONLY the required input upfront,
            // keeping connection name / Base URL / auth / headers collapsed under Advanced.
            let is_local_server = ed.is_local_server();
            let adv_open = ed.advanced_open;
            let weak = cx.entity().downgrade();
            let advanced = reveal_lazy("ob-provider-adv-reveal", adv_open, move |_, cx| {
                weak.update(cx, |this, cx| {
                    let Some(ed) = &this.editor else {
                        return div().into_any_element();
                    };
                    let (auth_fields, connection_fields) = Self::render_extra_fields(
                        ed,
                        ed.is_busy(),
                        true,
                        ed.is_local_server(),
                        p,
                        scheme,
                        cx,
                    );
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .pt(px(8.))
                        .child(auth_fields)
                        .child(connection_fields)
                        .into_any_element()
                })
                .unwrap_or_else(|_| div().into_any_element())
            });

            if is_local_server {
                form = form.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(field_label(
                            ui_text!("settings.providers.provider_editor_subpage.url"),
                            &p,
                        ))
                        .child(
                            input_shell(&p, Input::new(&ed.url_input))
                                .when(busy, |d| d.opacity(0.55)),
                        ),
                );
            } else if ed.options.shows_key(false) {
                form = form.child(Self::render_key_input_field(ed, busy, &p, cx));
            }

            form = form.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .items_start()
                    .pt(px(6.))
                    .border_t_1()
                    .border_color(surface_border(&p))
                    .child(
                        mumo_button(
                            "ob-provider-adv-toggle",
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            &p,
                        )
                        .disabled(busy)
                        .focus_visible(move |button| button.bg(rgba_alpha(p.ring, 0.18)))
                        .child(icon(
                            if adv_open {
                                I::CaretDown
                            } else {
                                I::CaretRight
                            },
                            13.,
                        ))
                        .child(ui_text!(
                            "settings.providers.provider_editor_subpage.auth_header_settings"
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(ed) = &mut this.editor {
                                ed.advanced_open = !ed.advanced_open;
                                cx.notify();
                            }
                        })),
                    )
                    .child(div().w_full().child(advanced)),
            );

            return form.child(test_card).into_any_element();
        }

        // Provider Choice Screen: 3 equal-sized primary cards (Gemini, ChatGPT, Translate on this PC)
        // + compact collapsible "Other connection options" disclosure.
        let saved = crate::onboarding::list_providers(&self.paths);
        let local_count = installed_count(&self.paths);
        let narrow = window.viewport_size().width < px(560.);

        let is_preset_connected = |preset: ProviderPreset| -> bool {
            if preset.kind == ProviderKind::ManagedLocal {
                local_count.is_some_and(|count| count > 0)
            } else {
                preset.existing(&saved).is_some_and(preset_is_ready)
                    && (preset.default_auth_mode != AuthMode::OAuth || self.chatgpt_connected)
            }
        };

        let primary_grid = div()
            .grid()
            .grid_cols(if narrow { 1 } else { 3 })
            .gap(px(12.))
            .w_full()
            .children(PRIMARY_PRESETS.into_iter().map(|preset| {
                let is_conn = is_preset_connected(preset);
                let description =
                    if preset.kind == ProviderKind::ManagedLocal && local_count.is_none() {
                        ui_text!("settings.providers.local_models_subpage.list_unavailable")
                    } else {
                        (preset.description)()
                    };
                row_button(
                    SharedString::from(format!("ob-primary-card-{}", preset.preset_id)),
                    rgba_alpha(p.muted, 0.50),
                    rgb(p.foreground.rgb()).into(),
                    &p,
                    window,
                    cx,
                )
                .disabled(is_conn)
                .accessibility_label((preset.name)())
                .flex()
                .flex_col()
                .justify_start()
                .w_full()
                .h_full()
                .min_h(px(148.))
                .p(px(16.))
                .rounded(px(SETTINGS_CARD_RADIUS))
                .border_1()
                .border_color(surface_border(&p))
                .focus_visible(move |card| card.border_color(rgb(p.ring.rgb())))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_preset_editor(preset, window, cx);
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .child(logo_tile(preset.preset_id, preset.kind, &p))
                                .when(is_conn, |row| {
                                    row.child(
                                        div()
                                            .px(px(8.))
                                            .py(px(2.))
                                            .rounded_full()
                                            .bg(rgba_alpha(p.primary, 0.15))
                                            .text_color(rgb(p.primary.rgb()))
                                            .text_size(px(10.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(ui_text!(
                                                "onboarding.providers.connected_badge"
                                            )),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.foreground.rgb()))
                                .child((preset.name)()),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(17.))
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(description),
                        ),
                )
            }));

        let other_open = self.other_presets_open;
        let weak_other = cx.entity().downgrade();
        let other_list = reveal_lazy("ob-other-presets-reveal", other_open, move |window, cx| {
            weak_other
                .update(cx, |this, cx| {
                    let p = this.palette;
                    group_surface(&p)
                        .children(OTHER_PRESETS.into_iter().enumerate().map(|(i, preset)| {
                            let is_conn = preset.existing(&saved).is_some_and(preset_is_ready);
                            let content = group_row(&p, i > 0)
                                .w_full()
                                .child(logo_tile(preset.preset_id, preset.kind, &p))
                                .child(row_copy((preset.name)(), Some((preset.description)()), &p))
                                .child(if is_conn {
                                    div()
                                        .px(px(9.))
                                        .py(px(2.))
                                        .rounded_full()
                                        .bg(rgba_alpha(p.primary, 0.15))
                                        .text_color(rgb(p.primary.rgb()))
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(ui_text!("onboarding.providers.connected_badge"))
                                        .into_any_element()
                                } else {
                                    div()
                                        .text_color(rgb(p.muted_foreground.rgb()))
                                        .child(icon(I::Plus, 15.))
                                        .into_any_element()
                                });
                            row_button(
                                SharedString::from(format!("ob-preset-row-{}", preset.preset_id)),
                                gpui_kit::Hsla::transparent_black(),
                                rgb(p.foreground.rgb()).into(),
                                &p,
                                window,
                                cx,
                            )
                            .w_full()
                            .grouped_corners(i, OTHER_PRESETS.len())
                            .disabled(is_conn)
                            .accessibility_label((preset.name)())
                            .focus_visible(move |row| row.bg(rgba_alpha(p.ring, 0.18)))
                            .child(content)
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.open_preset_editor(preset, window, cx);
                                },
                            ))
                        }))
                        .into_any_element()
                })
                .unwrap_or_else(|_| div().into_any_element())
        });

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .w_full()
            .child(primary_grid)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .items_start()
                    .child(
                        mumo_button(
                            "ob-other-presets-toggle",
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            &p,
                        )
                        .focus_visible(move |button| button.bg(rgba_alpha(p.ring, 0.18)))
                        .child(icon(
                            if other_open {
                                I::CaretDown
                            } else {
                                I::CaretRight
                            },
                            13.,
                        ))
                        .child(ui_text!("settings.providers.preset_choices.other_options"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.other_presets_open = !this.other_presets_open;
                            cx.notify();
                        })),
                    )
                    .child(div().w_full().child(other_list)),
            )
            .into_any_element()
    }
}
