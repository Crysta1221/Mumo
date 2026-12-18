use super::*;
use crate::components::button::ButtonLabelExt as _;
use crate::components::button::row_button;
use crate::components::grouped_card::GroupedCardRow;
use crate::typography::{TextRole, TextRoleExt};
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
        let Some(catalog) = self.settings_catalog(cx) else {
            return empty_note(ui_text!("settings.providers.loading"), &p).into_any_element();
        };
        let saved = &catalog.files;
        if self.providers.choosing_preset {
            return self.preset_chooser_subpage(saved, window, cx);
        }
        let local_count = catalog.local_count;
        let show_local = local_count != Some(0);
        if saved.is_empty() && !show_local {
            return self.preset_choices(saved, window, cx).into_any_element();
        }

        let heading = section_heading()
            .child(row_copy(
                ui_text!("settings.providers.list.title"),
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
                .text_label(ui_text!("settings.providers.add_provider"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.providers.choosing_preset = true;
                    this.providers.preset_scroll = ScrollHandle::new();
                    cx.notify();
                })),
            );
        let mut card = group_surface(&p);

        let saved_count = saved.len();
        for (index, provider) in saved.iter().enumerate() {
            let kind = provider.kind().unwrap_or(ProviderKind::OpenaiCompat);
            let logo_id = provider.preset_id().unwrap_or(&provider.id).to_owned();
            let (status_text, tone) = provider_status(provider, &self.providers);
            let status_color = match tone {
                StatusTone::Muted => rgb(p.muted_foreground.rgb()),
                StatusTone::Connected => rgb(p.primary.rgb()),
                StatusTone::Warn => rgb(p.status.warn.color.rgb()),
            };
            let k_label = kind_label(kind);
            let display_name = crate::turn_config::provider_display_name(provider);
            let show_kind =
                k_label != display_name && provider.auth_mode() != Some(AuthMode::OAuth);
            let pid_toggle = provider.id.clone();
            let row_id = SharedString::from(format!("provider-row-{}", provider.id));
            let toggle_id = SharedString::from(format!("provider-enable-{}", provider.id));
            let edit_catalog = Arc::clone(&catalog);

            let row = row_button(
                row_id,
                Hsla::transparent_black(),
                rgb(p.foreground.rgb()).into(),
                &p,
                window,
                cx,
            )
            .accessibility_label(display_name.to_owned())
            .w_full()
            .min_h(px(64.))
            .grouped_corners(index, saved_count + usize::from(show_local))
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .py(px(12.))
            .cursor_pointer()
            .active(move |style| style.bg(active))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_provider_editor(
                    Some(edit_catalog.files[index].clone()),
                    None,
                    window,
                    cx,
                );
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
                                    .text_role(TextRole::InteractiveItem)
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(SharedString::from(display_name.to_owned())),
                            )
                            .when(show_kind, |row| {
                                row.child(
                                    div()
                                        .text_role(TextRole::Caption)
                                        .text_color(rgb(p.muted_foreground.rgb()))
                                        .child(k_label),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_role(TextRole::Helper)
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
                    .when(index > 0, |row| {
                        row.border_t_1().border_color(rgb(p.border.rgb()))
                    })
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
                                        "settings.providers.form.toggle_accessible_name",
                                        display_name
                                    ))
                                    .on_toggle(cx.listener(move |this, &next, _, cx| {
                                        this.toggle_provider_enabled(&pid_toggle, next, cx);
                                    })),
                            ),
                    ),
            );
        }

        let card = card.when(show_local, |card| {
            let subtitle = match local_count {
                Some(count) => ui_fmt!(
                    "settings.providers.list.local_model_count",
                    local_count = count
                ),
                None => ui_text!("settings.providers.local_models.list_unavailable").to_owned(),
            };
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
                        .grouped_corners(saved_count, saved_count + 1)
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
        let muted = rgb(p.muted_foreground.rgb());
        group_surface(&p).children(presets::PRESETS.iter().copied().enumerate().map(
            |(position, preset)| {
                let added = preset.existing(saved).is_some();
                let row = row_button(
                    ("preset-choice", position),
                    Hsla::transparent_black(),
                    rgb(p.foreground.rgb()).into(),
                    &p,
                    window,
                    cx,
                )
                .w_full()
                .disabled(added)
                .accessibility_label((preset.name)())
                .grouped_corners(position, presets::PRESETS.len())
                .child(
                    group_row(&p, false)
                        .w_full()
                        .child(logo_tile(preset.preset_id, preset.kind, &p))
                        .child(row_copy((preset.name)(), Some((preset.description)()), &p))
                        .child(if added {
                            added_label(&p)
                        } else {
                            div().text_color(muted).child(icon(I::Plus, 16.))
                        }),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_provider_preset(preset, window, cx);
                }));
                div()
                    .when(position > 0, |row| {
                        row.border_t_1().border_color(rgb(p.border.rgb()))
                    })
                    .child(row)
            },
        ))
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
                    .text_role(TextRole::InteractiveItem)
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
            None,
        )
    }
}

fn added_label(p: &ThemePalette) -> gpui_kit::Div {
    div()
        .flex_shrink_0()
        .text_role(TextRole::CompactBadge)
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p.foreground.rgb()))
        .child(ui_text!("settings.providers.preset_choices.added"))
}
