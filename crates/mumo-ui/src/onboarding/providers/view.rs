use super::super::StageLayout;
use super::*;
use crate::components::button::ButtonLabelExt as _;
use crate::{
    components::SmoothScrollExt,
    typography::{TextRole, TextRoleExt},
};
use gpui_kit::{StatefulInteractiveElement, base::Scrollbar};

impl OnboardingView {
    pub(in super::super) fn render_providers(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(local) = &self.local_setup {
            return self.render_local_setup(local, window, cx);
        }

        if let Some(ed) = &self.editor {
            return if ed.is_chatgpt_oauth() {
                self.render_oauth_editor(ed, cx)
            } else {
                self.render_api_key_editor(ed, cx)
            };
        }

        self.render_provider_catalog(window, cx)
    }

    fn render_oauth_editor(
        &self,
        ed: &OnboardingProviderEditor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let busy = ed.is_busy();
        let connected = ed.oauth_status.connected && !ed.oauth_status.needs_reauth;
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

        col.child(
            group_surface(&p).child(
                crate::providers::oauth_status_card(
                    &p,
                    ed.oauth_status.email.as_deref(),
                    ed.models_fetch_failed
                        .then(|| ui_text!("onboarding.providers.retry_hint")),
                )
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
                            .text_label(ui_text!("settings.providers.oauth.sign_out"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sign_out_onboarding_oauth(cx);
                            })),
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
        ))
        .into_any_element()
    }

    fn render_api_key_editor(
        &self,
        ed: &OnboardingProviderEditor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let scheme = self.scheme;
        let busy = ed.is_busy();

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
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.test_onboarding_provider(window, cx);
                    })),
                ),
        );

        let hint = if ed.can_retry_fetch() {
            Some(ui_text!("onboarding.providers.key_saved_retry_hint"))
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
                            .text_role(TextRole::Helper)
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
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(field_label(
                                    ui_text!("settings.providers.fields.protocol"),
                                    &p,
                                ))
                                .child(
                                    mumo_select(
                                        "ob-provider-gw-kind",
                                        GATEWAY_KINDS
                                            .iter()
                                            .map(|(k, label)| SelectOption::new(k.id(), label()))
                                            .collect(),
                                        ed.kind.id(),
                                        &p,
                                        scheme,
                                    )
                                    .w_full(true)
                                    .accessibility_label(ui_text!(
                                        "settings.providers.fields.protocol"
                                    ))
                                    .disabled(busy)
                                    .on_change(cx.listener(
                                        |this, key, _, cx| {
                                            if let Some((kind, _)) =
                                                GATEWAY_KINDS.iter().find(|(k, _)| k.id() == *key)
                                                && let Some(ed) = &mut this.editor
                                            {
                                                ed.kind = *kind;
                                                cx.notify();
                                            }
                                        },
                                    )),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(field_label(
                            ui_text!("settings.providers.form.gateway_url"),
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

            let (auth_fields, connection_fields) =
                self.render_extra_fields(ed, busy, false, false, p, cx);
            let key_field = ed
                .options
                .shows_key()
                .then(|| self.render_key_input_field(ed, busy, &p, cx));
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
                let (auth_fields, connection_fields) =
                    this.render_extra_fields(ed, ed.is_busy(), true, ed.is_local_server(), p, cx);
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
                    .child(field_label(ui_text!("settings.providers.form.url"), &p))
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
        } else if ed.options.shows_key() {
            form = form.child(self.render_key_input_field(ed, busy, &p, cx));
        }

        form.child(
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
                    .focus_visible(move |button| button.bg(rgba_alpha(p.ring, 0.18)))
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
                            if let Some(ed) = &mut this.editor {
                                ed.advanced_open = !ed.advanced_open;
                                cx.notify();
                            }
                        }),
                    ),
                )
                .child(div().w_full().child(advanced)),
        )
        .child(test_card)
        .into_any_element()
    }

    fn render_provider_catalog(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let count = PRIMARY_PRESETS.len() + OTHER_PRESETS.len();
        let rows = div().flex().flex_col().w_full().children(
            PRIMARY_PRESETS
                .iter()
                .chain(OTHER_PRESETS.iter())
                .copied()
                .enumerate()
                .map(|(i, preset)| {
                    let selected = self.selected_preset == Some(preset.preset_id);
                    let row = group_row(&p, false)
                        .relative()
                        .when(i > 0, |row| {
                            let inset = px(crate::settings::parts::SETTINGS_CARD_RADIUS);
                            row.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left(inset)
                                    .right(inset)
                                    .h(px(1.))
                                    .bg(rgb(p.border.rgb())),
                            )
                        })
                        .w_full()
                        .min_w_0()
                        .text_left()
                        .child(logo_tile(preset.preset_id, preset.kind, &p))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_x(px(9.))
                                        .child(
                                            div()
                                                .text_role(TextRole::InteractiveItem)
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(p.foreground.rgb()))
                                                .child((preset.name)()),
                                        )
                                        .when(i < PRIMARY_PRESETS.len(), |title| {
                                            title.child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .flex_shrink_0()
                                                    .h(px(17.))
                                                    .px(px(8.))
                                                    .rounded_full()
                                                    .bg(rgba_alpha(p.primary, 0.15))
                                                    .text_color(rgb(p.primary.rgb()))
                                                    .text_role(TextRole::CompactBadge)
                                                    .child(ui_text!(
                                                        "onboarding.providers.recommended_badge"
                                                    )),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_role(TextRole::Helper)
                                        .text_color(rgb(p.muted_foreground.rgb()))
                                        .line_clamp(2)
                                        .child((preset.description)()),
                                ),
                        )
                        .child(
                            div()
                                .w(px(18.))
                                .flex_shrink_0()
                                .text_color(rgb(p.primary.rgb()))
                                .when(selected, |slot| slot.child(icon(I::Check, 18.))),
                        );
                    row_button(
                        SharedString::from(format!("ob-preset-row-{}", preset.preset_id)),
                        if selected {
                            rgba_alpha(p.primary, 0.08)
                        } else {
                            gpui_kit::Hsla::transparent_black()
                        },
                        rgb(p.foreground.rgb()).into(),
                        &p,
                        window,
                        cx,
                    )
                    .w_full()
                    .flex_shrink_0()
                    .selected(selected)
                    .aria_toggled(selected.into())
                    .grouped_corners(i, count)
                    .accessibility_label((preset.name)())
                    .focus_visible(move |row| row.bg(rgba_alpha(p.ring, 0.18)))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_preset(preset, cx)))
                    .child(row)
                }),
        );
        let layout = StageLayout::for_window(window);
        group_surface(&p)
            .flex_shrink_0()
            .h(px(layout.list_height))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .id("ob-provider-catalog")
                            .size_full()
                            .overflow_y_scroll()
                            .smooth_scroll(&self.provider_scroll)
                            .child(rows),
                    )
                    .child(Scrollbar::vertical(&self.provider_scroll)),
            )
            .into_any_element()
    }
}
