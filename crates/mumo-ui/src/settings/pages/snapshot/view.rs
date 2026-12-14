use super::*;
impl SettingsView {
    pub(in crate::settings) fn snapshot_page(
        &self,
        settings: &SettingsFile,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let enabled = flag(settings, "snapshotEnabled");
        let inpaint_enabled = flag(settings, "snapshotInpaintEnabled");
        let base_installed = self
            .ocr
            .as_ref()
            .is_some_and(|status| status.base_installed);
        let available = cfg!(windows) && self.snapshot.is_some();
        let locked = self.snapshot_ui.is_locked();
        let has_translation_model = self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.has_translation_model());
        let readiness_notice = if available && self.ocr.is_some() {
            match (base_installed, has_translation_model) {
                (true, true) => None,
                (false, true) => Some((
                    ui_text!("settings.snapshot.snapshot_page.readiness_missing_ocr"),
                    false,
                )),
                (true, false) => Some((
                    ui_text!("settings.snapshot.snapshot_page.readiness_missing_model"),
                    true,
                )),
                (false, false) => Some((
                    ui_text!("settings.snapshot.snapshot_page.readiness_missing_both"),
                    true,
                )),
            }
        } else {
            None
        };

        let toggles = parts::group_surface(&p)
            .opacity(if available { 1.0 } else { 0.55 })
            .child(
                parts::group_row(&p, false)
                    .child(
                        div()
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(icon(I::Crop, 18.)),
                    )
                    .child(parts::row_copy(
                        ui_text!("settings.snapshot.snapshot_page.snapshot_enabled"),
                        Some(ui_text!(
                            "settings.snapshot.snapshot_page.region_translation_display"
                        )),
                        &p,
                    ))
                    .child(
                        mumo_switch(
                            "snapshotEnabled",
                            enabled || self.snapshot_ui.pending_enable_base,
                            &p,
                            self.scheme,
                        )
                        .disabled(!available || self.ocr.is_none() || locked)
                        .accessibility_label(ui_text!(
                            "settings.snapshot.snapshot_page.snapshot_enabled"
                        ))
                        .on_toggle({
                            let entity = cx.entity().downgrade();
                            move |&checked, _, cx| {
                                let _ = entity.update(cx, |this, cx| {
                                    if !checked {
                                        this.snapshot_ui.pending_enable_base = false;
                                        this.set_extra(
                                            SettingsChange::Snapshot,
                                            "snapshotEnabled",
                                            false,
                                            cx,
                                        );
                                        return;
                                    }
                                    if this
                                        .ocr
                                        .as_ref()
                                        .is_some_and(|status| status.base_installed)
                                    {
                                        this.set_extra(
                                            SettingsChange::Snapshot,
                                            "snapshotEnabled",
                                            true,
                                            cx,
                                        );
                                    } else {
                                        this.open_confirm_download_dialog("base", true, cx);
                                    }
                                });
                            }
                        }),
                    ),
            )
            .child(
                parts::group_row(&p, true)
                    .child(
                        div()
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(icon(I::Image, 18.)),
                    )
                    .child(parts::row_copy(
                        ui_text!("settings.snapshot.snapshot_page.inpaint_enabled"),
                        Some(ui_text!("settings.snapshot.snapshot_page.inpaint_desc")),
                        &p,
                    ))
                    .child(
                        mumo_switch(
                            "snapshotInpaintEnabled",
                            inpaint_enabled || self.snapshot_ui.pending_enable_inpaint,
                            &p,
                            self.scheme,
                        )
                        .disabled(!available || self.ocr.is_none() || locked)
                        .accessibility_label(ui_text!(
                            "settings.snapshot.snapshot_page.inpaint_enabled"
                        ))
                        .on_toggle({
                            let entity = cx.entity().downgrade();
                            move |&checked, _, cx| {
                                let _ = entity.update(cx, |this, cx| {
                                    if !checked {
                                        this.snapshot_ui.pending_enable_inpaint = false;
                                        this.set_extra(
                                            SettingsChange::Snapshot,
                                            "snapshotInpaintEnabled",
                                            false,
                                            cx,
                                        );
                                        return;
                                    }
                                    if this
                                        .ocr
                                        .as_ref()
                                        .is_some_and(|status| status.inpaint_installed)
                                    {
                                        this.set_extra(
                                            SettingsChange::Snapshot,
                                            "snapshotInpaintEnabled",
                                            true,
                                            cx,
                                        );
                                    } else {
                                        this.open_confirm_download_dialog(
                                            models::INPAINT_PACK_ID,
                                            true,
                                            cx,
                                        );
                                    }
                                });
                            }
                        }),
                    ),
            );

        let model_heading = parts::section_heading().child(parts::row_copy(
            ui_text!("settings.snapshot.snapshot_page.ocr_model"),
            None,
            &p,
        ));
        let mut models_card = parts::group_surface(&p);
        match &self.ocr {
            None => {
                if available {
                    models_card = models_card.child(
                        div()
                            .min_h(px(112.))
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(8.))
                            .text_size(px(14.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(if cx.reduce_motion() {
                                icon(I::CircleNotch, 24.).into_any_element()
                            } else {
                                spinning_svg(
                                    "circle-notch",
                                    24.,
                                    1000,
                                    rgb(p.muted_foreground.rgb()).into(),
                                )
                                .into_any_element()
                            })
                            .child(ui_text!("settings.snapshot.snapshot_page.model_2")),
                    );
                } else {
                    models_card = models_card.child(self.ocr_row("base", false, 0, false, cx));
                }
            }
            Some(status) => {
                models_card = models_card
                    .child(self.ocr_row(
                        "base",
                        status.base_installed,
                        status.base_size_bytes,
                        base_installed,
                        cx,
                    ))
                    .child(
                        div()
                            .border_t_1()
                            .border_color(rgb(p.border.rgb()))
                            .pt(px(12.))
                            .pb(px(4.))
                            .child(
                                div()
                                    .px(px(16.))
                                    .pb(px(4.))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child(ui_text!(
                                        "settings.snapshot.snapshot_page.add_language"
                                    )),
                            )
                            .children(status.packs.iter().enumerate().map(|(index, pack)| {
                                self.ocr_row(
                                    pack.id,
                                    pack.installed,
                                    pack.size_bytes,
                                    base_installed,
                                    cx,
                                )
                                .when(index > 0, |row| {
                                    row.border_t_1().border_color(rgba_alpha(p.border, 0.6))
                                })
                            })),
                    );
            }
        }

        let inpaint_section = match &self.ocr {
            Some(status) => Some(parts::settings_group(
                parts::section_heading().child(parts::row_copy(
                    ui_text!("settings.snapshot.snapshot_page.inpaint_model"),
                    None,
                    &p,
                )),
                parts::group_surface(&p).child(self.ocr_row(
                    models::INPAINT_PACK_ID,
                    status.inpaint_installed,
                    status.inpaint_size_bytes,
                    base_installed,
                    cx,
                )),
            )),
            None if !available => Some(parts::settings_group(
                parts::section_heading().child(parts::row_copy(
                    ui_text!("settings.snapshot.snapshot_page.inpaint_model"),
                    None,
                    &p,
                )),
                parts::group_surface(&p).child(self.ocr_row(
                    models::INPAINT_PACK_ID,
                    false,
                    0,
                    false,
                    cx,
                )),
            )),
            None => None,
        };

        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .when(!available, |body| {
                body.child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(p.muted_foreground.rgb()))
                        .child(ui_text!("settings.snapshot.snapshot_page.label")),
                )
            })
            .when_some(readiness_notice, |body, (notice, needs_model)| {
                body.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .px(px(16.))
                        .py(px(12.))
                        .rounded(px(14.))
                        .border_1()
                        .border_color(rgba_alpha(p.status.warn.color, 0.35))
                        .bg(rgba_alpha(p.status.warn.color, 0.08))
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .min_w(px(180.))
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(13.))
                                .text_color(rgb(p.foreground.rgb()))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(rgb(p.status.warn.color.rgb()))
                                        .child(icon(I::WarningCircle, 16.)),
                                )
                                .child(notice),
                        )
                        .when(needs_model, |row| {
                            row.child(
                                mumo_button(
                                    "snapshot-readiness-open-models",
                                    ButtonVariant::Outline,
                                    ButtonSize::Sm,
                                    &p,
                                )
                                .child(ui_text!("settings.snapshot.snapshot_page.open_models"))
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.navigate(SettingsSection::Models, true, window, cx);
                                    },
                                )),
                            )
                        }),
                )
            })
            .child(toggles)
            .child(parts::settings_group(model_heading, models_card))
            .children(inpaint_section)
            .into_any_element()
    }

    fn ocr_row(
        &self,
        id: &'static str,
        installed: bool,
        size: u64,
        base_installed: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let primary_model = id == "base" || id == models::INPAINT_PACK_ID;
        let base = id == "base";
        let inpaint = id == models::INPAINT_PACK_ID;
        let locked = self.snapshot_ui.is_locked();
        let (label, hint, mark, flag_code) = ocr_pack(id);
        let size_label = if installed && size > 0 {
            format_bytes(size)
        } else {
            estimated_download_size(id)
        };
        let row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .min_h(px(if primary_model { 64. } else { 52. }))
            .px(px(16.))
            .py(px(if primary_model { 12. } else { 8. }))
            .when(primary_model, |row| row.flex_wrap())
            .when(!primary_model, |row| {
                row.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .rounded_full()
                        .bg(rgb(p.muted.rgb()))
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(flag_code.and_then(|code| flag_image(code, 56)).map_or_else(
                            || div().child(mark).into_any_element(),
                            |image| img(image).size(px(28.)).into_any_element(),
                        )),
                )
            })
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
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(label),
                            )
                            .when(installed, |title| {
                                title.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .text_color(rgb(p.primary.rgb()))
                                        .when(primary_model, |badge| {
                                            badge
                                                .rounded_full()
                                                .bg(rgba_alpha(p.primary, 0.15))
                                                .px(px(8.))
                                                .py(px(2.))
                                                .text_size(px(12.))
                                                .font_weight(FontWeight::MEDIUM)
                                        })
                                        .child(icon_weighted(
                                            I::CheckCircle,
                                            14.,
                                            PhosphorWeight::Fill,
                                        ))
                                        .when(primary_model, |badge| {
                                            badge.child(ui_text!(
                                                "settings.snapshot.ocr_row.installed"
                                            ))
                                        }),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(format!("{hint} / {size_label}")),
                    ),
            );
        let action: AnyElement = if installed {
            let delete_label = if primary_model {
                label.to_owned()
            } else {
                ui_fmt!("settings.snapshot.ocr_row.pack_suffix", label = label)
            };
            mumo_button(
                format!("ocr-remove-{id}"),
                ButtonVariant::Destructive,
                ButtonSize::IconSm,
                &p,
            )
            .disabled(!cfg!(windows) || self.snapshot.is_none() || locked)
            .accessibility_label(ui_fmt!("settings.snapshot.ocr_row.remove", model = label))
            .child(icon(I::Trash, 16.))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.snapshot_ui.is_locked() {
                    return;
                }
                this.snapshot_ui.deleting = Some(DeleteTarget {
                    pack_id: id,
                    label: delete_label.clone(),
                });
                cx.notify();
            }))
            .into_any_element()
        } else {
            let download_label = if primary_model {
                label.to_owned()
            } else {
                ui_fmt!("settings.snapshot.ocr_row.pack_suffix", label = label)
            };
            let blocked = !cfg!(windows)
                || self.snapshot.is_none()
                || locked
                || (!base && !inpaint && !base_installed);
            mumo_button(
                format!("ocr-install-{id}"),
                if base {
                    ButtonVariant::Default
                } else {
                    ButtonVariant::Outline
                },
                ButtonSize::Sm,
                &p,
            )
            .disabled(blocked)
            .child(icon(I::DownloadSimple, 16.))
            .child(ui_text!("settings.snapshot.ocr_row.label_5"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.start_direct_download(id, download_label.clone(), cx);
            }))
            .into_any_element()
        };
        row.child(action)
    }
}

fn ocr_pack(
    id: &str,
) -> (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
) {
    match id {
        "base" => (
            ui_text!("settings.snapshot.snapshot_page.model_3"),
            ui_text!("settings.snapshot.ocr_pack.base"),
            "",
            None,
        ),
        models::INPAINT_PACK_ID => (
            ui_text!("settings.snapshot.ocr_pack.inpaint_title"),
            ui_text!("settings.snapshot.ocr_pack.inpaint_hint"),
            "",
            None,
        ),
        "korean" => (
            ui_text!("settings.snapshot.ocr_pack.korean"),
            ui_text!("settings.snapshot.ocr_pack.hangul"),
            "",
            Some("kr"),
        ),
        "cyrillic" => (
            ui_text!("settings.snapshot.ocr_pack_label.label"),
            ui_text!("settings.snapshot.ocr_pack.cyrillic"),
            "Ж",
            None,
        ),
        "arabic" => (
            ui_text!("settings.snapshot.ocr_pack_label.label_2"),
            ui_text!("settings.snapshot.ocr_pack.arabic"),
            "ع",
            None,
        ),
        "th" => (
            ui_text!("settings.snapshot.ocr_pack_label.label_3"),
            ui_text!("settings.snapshot.ocr_pack.thai"),
            "",
            Some("th"),
        ),
        "devanagari" => (
            ui_text!("settings.snapshot.ocr_pack_label.label_4"),
            ui_text!("settings.snapshot.ocr_pack.devanagari"),
            "अ",
            None,
        ),
        "ta" => (
            ui_text!("settings.snapshot.ocr_pack_label.label_5"),
            ui_text!("settings.snapshot.ocr_pack.tamil"),
            "த",
            None,
        ),
        "te" => (
            ui_text!("settings.snapshot.ocr_pack_label.label_6"),
            ui_text!("settings.snapshot.ocr_pack.telugu"),
            "త",
            None,
        ),
        _ => (
            ui_text!("settings.snapshot.ocr_pack_label.language"),
            "",
            "",
            None,
        ),
    }
}
