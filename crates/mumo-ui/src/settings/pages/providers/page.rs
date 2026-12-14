use super::*;
use crate::{components::button::row_button, settings::parts::SETTINGS_CARD_RADIUS};
use gpui_kit::Hsla;

impl SettingsView {
    pub(in crate::settings) fn providers_page(
        &mut self,
        settings: &SettingsFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.local_models_open {
            return self.local_models_subpage(settings, window, cx);
        }
        if self.providers.editor.is_some() {
            return self.provider_editor_subpage(window, cx);
        }
        let p = self.palette;
        let scheme = self.scheme;
        let active = crate::motion::hover_strong_bg(&p);
        let store = ProviderStore::new(&self.paths);
        let ids = merged_provider_ids(&store, settings);
        let mut saved: Vec<ProviderFile> = ids
            .iter()
            .filter_map(|id| store.load(id).ok())
            .filter(|file| parse_kind(&file.kind) != ProviderKind::ManagedLocal)
            .collect();
        if self.providers.choosing_preset {
            return self.preset_chooser_subpage(&saved, window, cx);
        }
        let local_count = local_models::installed_count(&self.paths);
        if saved.is_empty() && local_count == 0 {
            return self.preset_choices(&saved, window, cx).into_any_element();
        }

        saved.sort_by_cached_key(|provider| {
            crate::turn_config::provider_display_name(provider).to_lowercase()
        });
        let heading = section_heading()
            .child(row_copy(
                ui_text!("settings.providers.providers_page.provider"),
                None,
                &p,
            ))
            .child(
                mumo_button(
                    "provider-add-btn",
                    ButtonVariant::Default,
                    ButtonSize::Default,
                    &p,
                )
                .child(icon(I::Plus, 15.))
                .child(ui_text!("settings.providers.add_provider"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.providers.choosing_preset = true;
                    this.providers.other_presets_open = true;
                    this.providers.preset_scroll = ScrollHandle::new();
                    cx.notify();
                })),
            );
        let mut card = group_surface(&p);

        let saved_count = saved.len();
        for (index, provider) in saved.into_iter().enumerate() {
            let kind = parse_kind(&provider.kind);
            let logo_id = provider
                .extra
                .get("presetId")
                .and_then(Value::as_str)
                .unwrap_or(&provider.id)
                .to_owned();
            let (status_text, tone) = provider_status(&provider, &self.providers);
            let status_color = match tone {
                StatusTone::Muted => rgb(p.muted_foreground.rgb()),
                StatusTone::Connected => rgb(p.primary.rgb()),
                StatusTone::Warn => rgb(p.status.warn.color.rgb()),
            };
            let k_label = kind_label(kind);
            let display_name = crate::turn_config::provider_display_name(&provider);
            let show_kind = k_label != display_name
                && parse_auth_mode(provider.extra.get("authMode")) != AuthMode::OAuth;
            let pid_toggle = provider.id.clone();
            let row_id = SharedString::from(format!("provider-row-{}", provider.id));
            let toggle_id = SharedString::from(format!("provider-enable-{}", provider.id));
            let edit_file = provider.clone();

            let row = row_button(
                row_id,
                Hsla::transparent_black(),
                rgb(p.foreground.rgb()).into(),
                &p,
                window,
                cx,
            )
            .w_full()
            .min_h(px(64.))
            .when(index == 0, |row| row.rounded_t(px(SETTINGS_CARD_RADIUS)))
            .when(index + 1 == saved_count && local_count == 0, |row| {
                row.rounded_b(px(SETTINGS_CARD_RADIUS))
            })
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .py(px(12.))
            .cursor_pointer()
            .active(move |style| style.bg(active))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_provider_editor(Some(edit_file.clone()), None, window, cx);
            }))
            .child(logo_tile(&logo_id, kind, &p))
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
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(SharedString::from(display_name.to_owned())),
                            )
                            .when(show_kind, |row| {
                                row.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.muted_foreground.rgb()))
                                        .child(k_label),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(status_color)
                            .truncate()
                            .child(SharedString::from(status_text)),
                    ),
            )
            .child(div().w(px(44.)).flex_shrink_0())
            .child(
                div()
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(icon(I::CaretRight, 16.)),
            );

            card = card.child(
                div()
                    .relative()
                    .when(index > 0, |row| row.border_t_1().border_color(rgb(p.border.rgb())))
                    .child(row)
                    .child(
                        div()
                            .absolute()
                            .right(px(44.))
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .child(
                                mumo_switch(toggle_id, provider.enabled, &p, scheme)
                                    .accessibility_label(ui_fmt!(
                                        "settings.providers.provider_editor_subpage.accessible_name",
                                        display_name
                                    ))
                                    .on_toggle(cx.listener(move |this, &next, _, cx| {
                                        this.toggle_provider_enabled(&pid_toggle, next, cx);
                                    })),
                            ),
                    ),
            );
        }

        let card = card.when(local_count > 0, |card| {
            let subtitle = ui_fmt!(
                "settings.providers.providers_page.model",
                local_count = local_count
            );
            card.child(
                div()
                    .when(saved_count > 0, |row| {
                        row.border_t_1().border_color(rgb(p.border.rgb()))
                    })
                    .child(
                        row_button(
                            "provider-row-mumo-local",
                            Hsla::transparent_black(),
                            rgb(p.foreground.rgb()).into(),
                            &p,
                            window,
                            cx,
                        )
                        .accessibility_label(ui_text!("settings.providers.local_llm"))
                        .w_full()
                        .min_h(px(64.))
                        .rounded_b(px(SETTINGS_CARD_RADIUS))
                        .when(saved_count == 0, |row| {
                            row.rounded_t(px(SETTINGS_CARD_RADIUS))
                        })
                        .px(px(16.))
                        .py(px(12.))
                        .gap(px(12.))
                        .cursor_pointer()
                        .active(move |style| style.bg(active))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_local_models(window, cx);
                        }))
                        .child(logo_tile("mumo-local", ProviderKind::ManagedLocal, &p))
                        .child(row_copy(
                            ui_text!("settings.providers.local_llm"),
                            Some(&subtitle),
                            &p,
                        ))
                        .child(
                            div()
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(icon(I::CaretRight, 16.)),
                        ),
                    ),
            )
        });
        settings_group(heading, card).into_any_element()
    }

    fn preset_choices(
        &self,
        saved: &[ProviderFile],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let p = self.palette;
        let narrow = window.viewport_size().width < px(640.);

        // 3 equal-sized primary cards matching Onboarding: Gemini, ChatGPT, このPCで翻訳.
        let primary_grid = div()
            .grid()
            .grid_cols(if narrow { 1 } else { 3 })
            .gap(px(12.))
            .w_full()
            .children(PRIMARY_PRESETS.into_iter().map(|preset| {
                let added = preset.existing(saved).is_some();
                row_button(
                    SharedString::from(format!("preset-primary-card-{}", preset.preset_id)),
                    rgba_alpha(p.muted, 0.50),
                    rgb(p.foreground.rgb()).into(),
                    &p,
                    window,
                    cx,
                )
                .disabled(added)
                .accessibility_label((preset.name)())
                .flex()
                .flex_col()
                .justify_start()
                .w_full()
                .h_full()
                .min_h(px(144.))
                .p(px(16.))
                .rounded(px(SETTINGS_CARD_RADIUS))
                .border_1()
                .border_color(surface_border(&p))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_provider_preset(preset, window, cx);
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
                                .child(logo_tile(preset.preset_id, preset.kind, &p))
                                .when(added, |row| row.child(added_label(&p))),
                        )
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.foreground.rgb()))
                                .child((preset.name)()),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(17.))
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child((preset.description)()),
                        ),
                )
            }));

        let other_open = self.providers.other_presets_open;
        let added = OTHER_PRESETS.map(|preset| preset.existing(saved).is_some());
        let weak = cx.entity().downgrade();
        let other_list = reveal_lazy(
            "settings-other-presets-reveal",
            other_open,
            move |window, cx| {
                weak.update(cx, |this, cx| {
                    let p = this.palette;
                    let muted = rgb(p.muted_foreground.rgb());
                    group_surface(&p)
                        .children(OTHER_PRESETS.into_iter().enumerate().map(
                            |(position, preset)| {
                                let added = added[position];
                                let row = row_button(
                                    ("preset-other-choice", position),
                                    Hsla::transparent_black(),
                                    rgb(p.foreground.rgb()).into(),
                                    &p,
                                    window,
                                    cx,
                                )
                                .w_full()
                                .disabled(added)
                                .accessibility_label((preset.name)())
                                .when(position == 0, |row| row.rounded_t(px(SETTINGS_CARD_RADIUS)))
                                .when(position + 1 == OTHER_PRESETS.len(), |row| {
                                    row.rounded_b(px(SETTINGS_CARD_RADIUS))
                                })
                                .child(
                                    group_row(&p, false)
                                        .w_full()
                                        .child(logo_tile(preset.preset_id, preset.kind, &p))
                                        .child(row_copy(
                                            (preset.name)(),
                                            Some((preset.description)()),
                                            &p,
                                        ))
                                        .child(if added {
                                            added_label(&p)
                                        } else {
                                            div().text_color(muted).child(icon(I::Plus, 16.))
                                        }),
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.open_provider_preset(preset, window, cx);
                                    },
                                ));
                                div()
                                    .when(position > 0, |row| {
                                        row.border_t_1().border_color(rgb(p.border.rgb()))
                                    })
                                    .child(row)
                            },
                        ))
                        .into_any_element()
                })
                .unwrap_or_else(|_| div().into_any_element())
            },
        );

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(primary_grid)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .items_start()
                    .child(
                        mumo_button(
                            "settings-other-presets-toggle",
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            &p,
                        )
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
                            this.providers.other_presets_open = !this.providers.other_presets_open;
                            cx.notify();
                        })),
                    )
                    .child(div().w_full().child(other_list)),
            )
    }

    fn preset_chooser_subpage(
        &mut self,
        saved: &[ProviderFile],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let card = self.preset_choices(saved, window, cx);
        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(back_button(
                "preset-back",
                false,
                &p,
                cx.listener(|this, _, _, cx| {
                    this.providers.choosing_preset = false;
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ui_text!("settings.providers.add_provider")),
            )
            .into_any_element();

        settings_subpage(
            "preset-chooser-subpage",
            header,
            &self.providers.preset_scroll,
            vec![card.into_any_element()],
            None,
        )
    }
}

fn added_label(p: &ThemePalette) -> gpui_kit::Div {
    div()
        .flex_shrink_0()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p.foreground.rgb()))
        .child(ui_text!("settings.providers.preset_choices.added"))
}
