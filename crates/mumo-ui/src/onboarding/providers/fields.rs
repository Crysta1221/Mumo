use super::*;

impl OnboardingView {
    pub(super) fn render_extra_fields(
        ed: &OnboardingProviderEditor,
        busy: bool,
        include_identity: bool,
        include_key: bool,
        p: mumo_core::theme::ThemePalette,
        scheme: mumo_core::theme::ColorScheme,
        cx: &mut Context<Self>,
    ) -> (Div, Div) {
        let mut auth_fields = div().flex().flex_col().gap(px(14.));

        if include_identity {
            auth_fields = auth_fields
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(field_label(
                            ui_text!("settings.providers.open_provider_editor.connection"),
                            &p,
                        ))
                        .child(
                            input_shell(&p, Input::new(&ed.name_input))
                                .when(busy, |d| d.opacity(0.55)),
                        ),
                )
                .when(!ed.is_local_server(), |col| {
                    col.child(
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
                    )
                });
        }

        if include_key {
            auth_fields = auth_fields.child(Self::render_key_input_field(ed, busy, &p, cx));
        }

        ed.options.render(
            auth_fields,
            busy,
            p,
            scheme,
            |this| this.editor.as_mut().map(|ed| &mut ed.options),
            cx,
        )
    }
    pub(super) fn render_key_input_field(
        ed: &OnboardingProviderEditor,
        busy: bool,
        p: &mumo_core::theme::ThemePalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let label = if requires_api_key(ed.kind, ed.options.auth_mode) {
            ui_text!("settings.providers.provider_editor_subpage.api_key")
        } else {
            ui_text!("settings.providers.provider_editor_subpage.api_key_optional")
        };
        let guide = api_key_guide(ed.kind, &ed.preset_id);
        let weak_err = cx.entity().downgrade();

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when_some(guide, |col, guide| {
                col.child(render_api_key_guide(
                    "ob-provider",
                    guide,
                    ed.key_guide_open,
                    busy,
                    p,
                    cx.listener(|this, _, _, cx| {
                        if let Some(ed) = &mut this.editor {
                            ed.key_guide_open = !ed.key_guide_open;
                            cx.notify();
                        }
                    }),
                    move |msg, _, cx| {
                        let _ = weak_err.update(cx, |this, cx| this.show_error(msg, cx));
                    },
                ))
            })
            .child(field_label(label, p))
            .child(ed.key_input.render("ob-provider-key-reveal", busy, p, cx))
    }

    pub(super) fn render_local_setup(
        &self,
        local: &LocalModelsState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut root = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .child(local.catalog(&p, window, cx));

        if local.page == LocalPage::Library && !local.installed.is_empty() {
            let mut installed_card = group_surface(&p);
            for (index, model) in local.installed.iter().enumerate() {
                installed_card = installed_card.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.))
                        .px(px(14.))
                        .py(px(10.))
                        .when(index > 0, |row| {
                            row.border_t_1().border_color(surface_border(&p))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(SharedString::from(local_model_label(&model.file))),
                        )
                        .child(
                            div()
                                .px(px(9.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(rgba_alpha(p.primary, 0.15))
                                .text_color(rgb(p.primary.rgb()))
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(ui_text!(
                                    "settings.providers.local_models_subpage.installed_badge"
                                )),
                        ),
                );
            }
            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(field_label(
                        ui_text!("settings.providers.local_models_subpage.add_model"),
                        &p,
                    ))
                    .child(installed_card),
            );
        }

        root.into_any_element()
    }
}
