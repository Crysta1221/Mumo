use super::*;
impl OnboardingView {
    pub(in super::super) fn render_ready(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let scheme = self.scheme;
        let settings = self.store.snapshot();

        let appearance_label = match settings.theme.as_str() {
            "light" => ui_text!("onboarding.appearance.light"),
            "dark" => ui_text!("onboarding.appearance.dark"),
            _ => ui_text!("onboarding.appearance.system"),
        };
        let preset_id = settings
            .extra
            .get("themeId")
            .and_then(Value::as_str)
            .unwrap_or(DEFAULT_THEME_ID);
        let preset_name = PRESETS
            .iter()
            .find(|pr| pr.id == preset_id)
            .map_or("Space", |pr| pr.name);

        let providers = crate::onboarding::list_providers(&self.paths);
        let local_models =
            mumo_core::byok::managed_local::local_models_list(&self.paths).unwrap_or_default();
        let mut provider_names: Vec<String> = providers
            .iter()
            .map(|pr| crate::turn_config::provider_display_name(pr).to_owned())
            .collect();
        if !local_models.is_empty() {
            provider_names.push(ui_text!("onboarding.providers.local_title").to_owned());
        }
        let provider_summary = if provider_names.is_empty() {
            ui_text!("onboarding.ready.no_providers").to_owned()
        } else {
            provider_names.join("・")
        };

        let models = load_models(&self.paths, &settings);
        let find_model = |role: Role| -> Option<String> {
            role_pin(&settings, role)
                .and_then(|pin| {
                    models
                        .iter()
                        .find(|m| m.reference == pin && role_allows(m, role))
                })
                .map(|m| format!("{} / {}", m.provider_name, m.name))
        };
        let translate_label = find_model(Role::Translate)
            .unwrap_or_else(|| ui_text!("onboarding.models.unassigned").to_owned());
        let model_summary = if let Some(talk_label) = find_model(Role::Talk) {
            ui_fmt!(
                "onboarding.ready.model_summary",
                translate = translate_label,
                talk = talk_label
            )
        } else {
            ui_fmt!(
                "onboarding.ready.model_summary_translate_only",
                translate = translate_label
            )
        };

        let summary_section = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .px(px(2.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ui_text!("onboarding.ready.section_summary")),
            )
            .child(
                group_surface(&p)
                    .child(
                        group_row(&p, false)
                            .child(row_copy(
                                ui_text!("onboarding.ready.row_appearance"),
                                Some(format!("{appearance_label} ／ {preset_name}").as_str()),
                                &p,
                            ))
                            .child(
                                mumo_button(
                                    "ob-edit-appearance",
                                    ButtonVariant::Ghost,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(ui_text!("onboarding.ready.edit"))
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.go_to_step(Step::Appearance, window, cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        group_row(&p, true)
                            .child(row_copy(
                                ui_text!("onboarding.ready.row_providers"),
                                Some(provider_summary.as_str()),
                                &p,
                            ))
                            .child(
                                mumo_button(
                                    "ob-edit-providers",
                                    ButtonVariant::Ghost,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(ui_text!("onboarding.ready.edit"))
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.go_to_step(Step::Providers, window, cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        group_row(&p, true)
                            .child(row_copy(
                                ui_text!("onboarding.ready.row_models"),
                                Some(model_summary.as_str()),
                                &p,
                            ))
                            .child(
                                mumo_button(
                                    "ob-edit-models",
                                    ButtonVariant::Ghost,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(ui_text!("onboarding.ready.edit"))
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.go_to_step(Step::Models, window, cx);
                                    },
                                )),
                            ),
                    ),
            );

        let base_installed = self.ocr.as_ref().is_some_and(|s| s.base_installed);
        let inpaint_installed = self.ocr.as_ref().is_some_and(|s| s.inpaint_installed);
        let snapshot_enabled = settings
            .extra
            .get("snapshotEnabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && base_installed;
        let inpaint_enabled = settings
            .extra
            .get("snapshotInpaintEnabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && inpaint_installed;
        let can_snapshot = cfg!(windows) && self.snapshot.is_some();

        let snapshot_section = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .px(px(2.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ui_text!("onboarding.ready.section_snapshot")),
            )
            .child(
                group_surface(&p)
                    .child(
                        group_row(&p, false)
                            .child(row_copy(
                                ui_text!("onboarding.ready.snapshot_toggle"),
                                None,
                                &p,
                            ))
                            .child(
                                mumo_switch("ob-snapshot-switch", snapshot_enabled, &p, scheme)
                                    .disabled(!can_snapshot || self.is_snapshot_download_active())
                                    .on_toggle(cx.listener(move |this, &next, _, cx| {
                                        if next && !base_installed {
                                            this.open_snapshot_download("base", cx);
                                        } else {
                                            this.patch_settings(
                                                SettingsChange::Snapshot,
                                                |s| {
                                                    s.extra.insert(
                                                        "snapshotEnabled".into(),
                                                        json!(next),
                                                    );
                                                },
                                                cx,
                                            );
                                        }
                                    })),
                            ),
                    )
                    .child(
                        group_row(&p, true)
                            .child(row_copy(
                                ui_text!("onboarding.ready.inpaint_toggle"),
                                None,
                                &p,
                            ))
                            .child(
                                mumo_switch("ob-inpaint-switch", inpaint_enabled, &p, scheme)
                                    .disabled(!can_snapshot || self.is_snapshot_download_active())
                                    .on_toggle(cx.listener(move |this, &next, _, cx| {
                                        if next && !inpaint_installed {
                                            this.open_snapshot_download(
                                                models::INPAINT_PACK_ID,
                                                cx,
                                            );
                                        } else {
                                            this.patch_settings(
                                                SettingsChange::Snapshot,
                                                |s| {
                                                    s.extra.insert(
                                                        "snapshotInpaintEnabled".into(),
                                                        json!(next),
                                                    );
                                                },
                                                cx,
                                            );
                                        }
                                    })),
                            ),
                    ),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .w_full()
            .child(summary_section)
            .child(snapshot_section)
            .into_any_element()
    }
}
