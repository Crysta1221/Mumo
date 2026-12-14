use super::*;

impl OnboardingView {
    fn render_kv_block(
        label: &'static str,
        add_label: &'static str,
        is_query: bool,
        busy: bool,
        rows: &[PairInputRow],
        p: &mumo_core::theme::ThemePalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut col = div().flex().flex_col().gap(px(6.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(field_label(label, p))
                .child(
                    mumo_button(
                        SharedString::from(format!("ob-kv-add-{label}")),
                        ButtonVariant::Ghost,
                        ButtonSize::Default,
                        p,
                    )
                    .disabled(busy)
                    .child(icon(I::Plus, 15.))
                    .child(add_label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(ed) = &mut this.editor {
                            let row = PairInputRow {
                                name: cx.new(|cx| {
                                    InputState::new(window, cx).placeholder(if is_query {
                                        ui_text!("settings.providers.kv_editor_block.key")
                                    } else {
                                        ui_text!("settings.providers.open_provider_editor.header")
                                    })
                                }),
                                value: cx.new(|cx| {
                                    InputState::new(window, cx).placeholder(ui_text!(
                                        "settings.providers.open_provider_editor.placeholder_2"
                                    ))
                                }),
                            };
                            if is_query {
                                ed.query_params.push(row);
                            } else {
                                ed.custom_headers.push(row);
                            }
                            cx.notify();
                        }
                    })),
                ),
        );

        for (index, row) in rows.iter().enumerate() {
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_1().min_w_0().child(
                        input_shell(p, Input::new(&row.name)).when(busy, |d| d.opacity(0.55)),
                    ))
                    .child(div().flex_1().min_w_0().child(
                        input_shell(p, Input::new(&row.value)).when(busy, |d| d.opacity(0.55)),
                    ))
                    .child(
                        mumo_button(
                            SharedString::from(format!("ob-kv-del-{label}-{index}")),
                            ButtonVariant::Destructive,
                            ButtonSize::Icon,
                            p,
                        )
                        .accessibility_label(ui_text!("common.delete"))
                        .child(icon(I::Trash, 16.))
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(ed) = &mut this.editor {
                                if is_query {
                                    if index < ed.query_params.len() {
                                        ed.query_params.remove(index);
                                    }
                                } else if index < ed.custom_headers.len() {
                                    ed.custom_headers.remove(index);
                                }
                                cx.notify();
                            }
                        })),
                    ),
            );
        }
        col
    }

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

        auth_fields = auth_fields.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field_label(
                    ui_text!("settings.providers.open_provider_editor.auth"),
                    &p,
                ))
                .child(
                    mumo_select(
                        "ob-provider-auth-mode",
                        AUTH_OPTIONS
                            .iter()
                            .map(|(_, key, label)| SelectOption::new(*key, label()))
                            .collect(),
                        auth_mode_key(ed.auth_mode),
                        &p,
                        scheme,
                    )
                    .w_full(true)
                    .disabled(busy)
                    .on_change(cx.listener(|this, key, _, cx| {
                        if let Some((mode, _, _)) =
                            AUTH_OPTIONS.iter().find(|(_, value, _)| value == key)
                            && let Some(ed) = &mut this.editor
                        {
                            ed.auth_mode = *mode;
                            cx.notify();
                        }
                    })),
                ),
        );

        if ed.auth_mode == AuthMode::CustomHeader {
            auth_fields = auth_fields.child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label(
                                ui_text!("settings.providers.open_provider_editor.header"),
                                &p,
                            ))
                            .child(
                                input_shell(&p, Input::new(&ed.auth_header_name))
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
                                    "settings.providers.provider_editor_subpage.field_label_2"
                                ),
                                &p,
                            ))
                            .child(
                                input_shell(&p, Input::new(&ed.auth_header_prefix))
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                    ),
            );
        }

        let connection_fields = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(Self::render_kv_block(
                ui_text!("settings.providers.provider_editor_subpage.custom_header"),
                ui_text!("settings.providers.provider_editor_subpage.header_add"),
                false,
                busy,
                &ed.custom_headers,
                &p,
                cx,
            ))
            .child(Self::render_kv_block(
                ui_text!("settings.providers.provider_editor_subpage.query"),
                ui_text!("settings.providers.provider_editor_subpage.add"),
                true,
                busy,
                &ed.query_params,
                &p,
                cx,
            ));

        (auth_fields, connection_fields)
    }

    pub(super) fn render_key_input_field(
        ed: &OnboardingProviderEditor,
        busy: bool,
        p: &mumo_core::theme::ThemePalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let label = if requires_api_key(ed.kind, ed.auth_mode) {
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
        local: &OnboardingLocalSetup,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let busy = local.is_busy();
        let hover = hover_bg(&p);
        let repo_input = local.repo_input.clone();

        let mut rec_card = group_surface(&p);
        for (index, item) in RECOMMENDED_LOCAL_MODELS.iter().enumerate() {
            let is_installed = local
                .installed
                .iter()
                .any(|m| m.repo.eq_ignore_ascii_case(item.repo));
            let is_selected = local
                .repository
                .as_ref()
                .is_some_and(|r| r.repo.eq_ignore_ascii_case(item.repo));
            let repo_id = item.repo;
            let input_for_click = repo_input.clone();
            let tag = if item.translation_only {
                ui_text!("settings.providers.local_models_subpage.recommended_tag_translate")
            } else {
                ui_text!("settings.providers.local_models_subpage.recommended_tag_chat")
            };
            rec_card = rec_card.child(
                div()
                    .id(("ob-local-rec", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(11.))
                    .when(index > 0, |row| {
                        row.border_t_1().border_color(surface_border(&p))
                    })
                    .when(is_selected, |row| row.bg(rgba_alpha(p.primary, 0.10)))
                    .when(!busy, |row| {
                        row.cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                input_for_click.update(cx, |input, cx| {
                                    input.set_value(repo_id, window, cx);
                                });
                                this.inspect_onboarding_local_repo(cx);
                            }))
                    })
                    .when(busy, |row| row.opacity(0.6))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(item.title),
                                    )
                                    .child(
                                        div()
                                            .px(px(7.))
                                            .py(px(1.))
                                            .rounded_full()
                                            .bg(rgba_alpha(p.primary, 0.12))
                                            .text_color(rgb(p.primary.rgb()))
                                            .text_size(px(10.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(tag),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(17.))
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child((item.description)()),
                            ),
                    )
                    .child(if is_installed {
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
                            ))
                            .into_any_element()
                    } else {
                        div()
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(icon(I::ArrowRight, 15.))
                            .into_any_element()
                    }),
            );
        }

        let mut add_body = div().flex().flex_col().gap(px(12.)).p(px(16.));
        let repo_form = div().child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field_label(
                    ui_text!("settings.providers.local_models_subpage.field_label"),
                    &p,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div().flex_1().min_w_0().child(
                                input_shell(&p, Input::new(&local.repo_input))
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                        )
                        .child(
                            mumo_button(
                                "ob-local-inspect",
                                ButtonVariant::Outline,
                                ButtonSize::Default,
                                &p,
                            )
                            .disabled(busy)
                            .child(if local.inspecting {
                                ui_text!("settings.providers.local_models_subpage.label")
                            } else {
                                ui_text!("settings.providers.local_models_subpage.model")
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.inspect_onboarding_local_repo(cx);
                            })),
                        ),
                ),
        );

        if local.inspecting {
            add_body = add_body.child(ui_text!("settings.providers.local_models_subpage.label"));
        } else if let Some(repo) = &local.repository {
            let weak_select = cx.entity().downgrade();
            let weak_err = cx.entity().downgrade();
            add_body = add_body.child(render_repository_picker(
                "ob-local",
                &self.paths,
                repo,
                local.selected_variant.as_deref(),
                local.variant_picker_open,
                busy,
                &p,
                LocalPickerCallbacks {
                    on_toggle_picker: Box::new(cx.listener(|this, _, _, cx| {
                        if let Some(local) = &mut this.local_setup {
                            local.variant_picker_open = !local.variant_picker_open;
                            cx.notify();
                        }
                    })),
                    on_select_variant: Box::new(move |file, _, _, cx| {
                        let _ = weak_select.update(cx, |this, cx| {
                            if let Some(local) = &mut this.local_setup {
                                local.selected_variant = Some(file);
                                local.variant_picker_open = false;
                                cx.notify();
                            }
                        });
                    }),
                    on_start_download: Box::new(cx.listener(|this, _, _, cx| {
                        this.start_onboarding_local_download(cx);
                    })),
                    on_open_terms_error: Box::new(move |msg, _, cx| {
                        let _ = weak_err.update(cx, |this, cx| this.show_error(msg, cx));
                    }),
                },
            ));
        }

        if let Some(active) = &local.downloading {
            add_body = add_body.child(render_download_progress(
                "ob-local",
                active,
                &p,
                cx.listener(|this, _, _, cx| {
                    this.cancel_onboarding_local_download(cx);
                }),
            ));
        }

        let mut root = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .child(rec_card)
            .when(busy || local.repository.is_some(), |root| {
                root.child(group_surface(&p).child(add_body))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div().flex().child(
                            mumo_button("ob-custom-repo", ButtonVariant::Ghost, ButtonSize::Sm, &p)
                                .disabled(busy)
                                .child(icon(
                                    if local.custom_repo_open {
                                        I::CaretDown
                                    } else {
                                        I::CaretRight
                                    },
                                    13.,
                                ))
                                .child(ui_text!("onboarding.providers.custom_repo"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(local) = &mut this.local_setup {
                                        local.custom_repo_open = !local.custom_repo_open;
                                        cx.notify();
                                    }
                                })),
                        ),
                    )
                    .when(local.custom_repo_open, |d| d.child(repo_form)),
            );

        if !local.installed.is_empty() {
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

        // Keep Ollama and LM Studio easily accessible from the local setup screen as well.
        let saved = crate::onboarding::list_providers(&self.paths);
        let ollama_preset = OTHER_PRESETS
            .iter()
            .copied()
            .find(|p| p.preset_id == "ollama" && !p.existing(&saved).is_some_and(preset_is_ready));
        let lmstudio_preset = OTHER_PRESETS.iter().copied().find(|p| {
            p.preset_id == "lmstudio" && !p.existing(&saved).is_some_and(preset_is_ready)
        });
        if ollama_preset.is_some() || lmstudio_preset.is_some() {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(8.))
                    .px(px(2.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(ui_text!("onboarding.providers.local_other_servers")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .when_some(ollama_preset, |row, preset| {
                                row.child(
                                    mumo_button(
                                        "ob-local-switch-ollama",
                                        ButtonVariant::Outline,
                                        ButtonSize::Sm,
                                        &p,
                                    )
                                    .disabled(busy)
                                    .child((preset.name)())
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.local_setup = None;
                                            this.open_preset_editor(preset, window, cx);
                                        },
                                    )),
                                )
                            })
                            .when_some(lmstudio_preset, |row, preset| {
                                row.child(
                                    mumo_button(
                                        "ob-local-switch-lmstudio",
                                        ButtonVariant::Outline,
                                        ButtonSize::Sm,
                                        &p,
                                    )
                                    .disabled(busy)
                                    .child((preset.name)())
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.local_setup = None;
                                            this.open_preset_editor(preset, window, cx);
                                        },
                                    )),
                                )
                            }),
                    ),
            );
        }

        root.into_any_element()
    }
}
