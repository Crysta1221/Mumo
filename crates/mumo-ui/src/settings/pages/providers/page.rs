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
        if self.providers.choosing_preset {
            return self.preset_chooser_subpage(window, cx);
        }

        let p = self.palette;
        let scheme = self.scheme;
        let active = crate::motion::hover_strong_bg(&p);
        let store = ProviderStore::new(&self.paths);
        let ids = merged_provider_ids(&store, settings);
        let saved: Vec<ProviderFile> = ids
            .iter()
            .filter_map(|id| store.load(id).ok())
            .filter(|file| parse_kind(&file.kind) != ProviderKind::ManagedLocal)
            .collect();
        let local_count = local_models::installed_count(&self.paths);
        if saved.is_empty() && local_count == 0 {
            return self.preset_choices(window, cx).into_any_element();
        }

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
                StatusTone::Good => rgb(p.chart[2].rgb()),
                StatusTone::Warn => rgb(p.chart[3].rgb()),
            };
            let k_label = kind_label(kind);
            let show_kind = k_label != provider.name;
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
                            .items_baseline()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(SharedString::from(provider.name.clone())),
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
                                    .accessibility_label(ui_fmt!("settings.providers.provider_editor_subpage.accessible_name",
                                        provider.name
                                    ))
                                    .on_toggle(cx.listener(move |this, &next, _, cx| {
                                        this.toggle_provider_enabled(&pid_toggle, next, cx);
                                    })),
                            ),
                    ),
            );
        }

        let card = card.when(local_count > 0, |card| {
            let subtitle = ui_fmt!("settings.providers.providers_page.model",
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

    fn preset_choices(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::Div {
        let p = self.palette;
        let muted = rgb(p.muted_foreground.rgb());
        let groups: [(&str, &[usize]); 3] = [
            (ui_text!("settings.providers.recommended"), &[0, 1, 2]),
            (
                ui_text!("settings.providers.preset_choices.label"),
                &[3, 4, 5],
            ),
            (
                ui_text!("settings.providers.preset_choices.local"),
                &[6, 7, 8],
            ),
        ];
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .children(groups.map(|(label, presets)| {
                let list = group_surface(&p).children(presets.iter().copied().enumerate().map(
                    |(position, index)| {
                        let preset = PRESETS[index];
                        let row = row_button(
                            ("preset-choice", index),
                            Hsla::transparent_black(),
                            rgb(p.foreground.rgb()).into(),
                            &p,
                            window,
                            cx,
                        )
                        .w_full()
                        .min_h(px(48.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(16.))
                        .py(px(8.))
                        .when(position == 0, |row| row.rounded_t(px(SETTINGS_CARD_RADIUS)))
                        .when(position + 1 == presets.len(), |row| {
                            row.rounded_b(px(SETTINGS_CARD_RADIUS))
                        })
                        .cursor_pointer()
                        .child(logo_tile(preset.preset_id, preset.kind, &p))
                        .child(row_copy((preset.name)(), Some((preset.description)()), &p))
                        .child(div().text_color(muted).child(icon(I::Plus, 16.)))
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
                ));
                settings_group(section_heading().child(row_copy(label, None, &p)), list)
            }))
    }

    fn preset_chooser_subpage(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let card = self.preset_choices(window, cx);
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
