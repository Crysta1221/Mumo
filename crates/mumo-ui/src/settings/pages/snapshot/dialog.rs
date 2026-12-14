use super::*;
impl SettingsView {
    pub(in crate::settings) fn snapshot_dialog(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let scheme = self.scheme;

        if let Some(target) = &self.snapshot_ui.deleting {
            let settings = self.store.snapshot();
            let snapshot_enabled = flag(&settings, "snapshotEnabled");
            let inpaint_enabled = flag(&settings, "snapshotInpaintEnabled");
            let pack_id = target.pack_id;
            let label = target.label.clone();
            let title = if pack_id == models::INPAINT_PACK_ID {
                ui_text!("settings.snapshot.ocr_row.confirm_remove_inpaint")
            } else {
                ui_text!("settings.snapshot.ocr_row.confirm_remove")
            };
            let description = if pack_id == "base" && snapshot_enabled {
                ui_fmt!(
                    "settings.snapshot.ocr_row.confirm_remove_base_active",
                    label = label
                )
            } else if pack_id == models::INPAINT_PACK_ID && inpaint_enabled {
                ui_fmt!(
                    "settings.snapshot.ocr_row.confirm_remove_inpaint_active",
                    label = label
                )
            } else {
                ui_fmt!(
                    "settings.snapshot.ocr_row.confirm_remove_desc",
                    label = label
                )
            };
            let busy = self.snapshot_ui.removing;
            return Some(confirm_delete_dialog(
                "snapshot-model-delete-confirm",
                true,
                title,
                description,
                ui_text!("common.delete"),
                busy,
                &p,
                scheme,
                cx.listener(|this, _, _, cx| {
                    if !this.snapshot_ui.removing {
                        this.snapshot_ui.deleting = None;
                        cx.notify();
                    }
                }),
                cx.listener(move |this, _, _, cx| {
                    this.remove_ocr(pack_id, label.clone(), cx);
                }),
            ));
        }

        let dialog = self.snapshot_ui.dialog.as_ref()?;
        let is_active = matches!(dialog.phase, DownloadPhase::Active { .. });
        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.foreground.rgb()))
                    .child(SharedString::from(dialog.title.clone())),
            )
            .when(!is_active, |hdr| {
                hdr.child(
                    mumo_icon_button(
                        "snapshot-dialog-close-x",
                        I::X,
                        ui_text!("settings.snapshot.dialog.close"),
                        ButtonSize::IconSm,
                        &p,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_snapshot_download_dialog();
                        cx.notify();
                    })),
                )
            });

        let (body, footer): (AnyElement, AnyElement) = match &dialog.phase {
            DownloadPhase::Confirm => {
                let (body, license_url) =
                    crate::components::snapshot_download::confirmation(dialog.pack_id, &p);
                let footer = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        mumo_button(
                            "snapshot-dialog-license",
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            &p,
                        )
                        .text_color(rgb(p.primary.rgb()))
                        .child(ui_text!("settings.snapshot.dialog.license"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Err(error) = open::that(license_url) {
                                this.error(error.to_string(), cx);
                            }
                        })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                mumo_button(
                                    "snapshot-dialog-cancel",
                                    ButtonVariant::Outline,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(ui_text!("common.cancel"))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.close_snapshot_download_dialog();
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                mumo_button(
                                    "snapshot-dialog-start",
                                    ButtonVariant::Default,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(icon(I::DownloadSimple, 16.))
                                .child(ui_text!("settings.snapshot.ocr_row.label_5"))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.begin_dialog_download(cx);
                                    },
                                )),
                            ),
                    )
                    .into_any_element();
                (body, footer)
            }
            DownloadPhase::Active {
                phase,
                received,
                total,
                cancelling,
                ..
            } => {
                let body = crate::components::snapshot_download::progress(
                    "snapshot-dialog-progress",
                    phase,
                    *received,
                    *total,
                    *cancelling,
                    &p,
                );
                let footer = div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(
                        mumo_button(
                            "snapshot-dialog-abort",
                            ButtonVariant::Outline,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(*cancelling)
                        .child(ui_text!("common.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_dialog_download(cx);
                        })),
                    )
                    .into_any_element();
                (body, footer)
            }
            DownloadPhase::Complete => {
                let body = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(140.))
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child(div().text_color(rgb(p.primary.rgb())).child(icon_weighted(
                        I::CheckCircle,
                        36.,
                        PhosphorWeight::Fill,
                    )))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.foreground.rgb()))
                            .child(ui_text!("settings.snapshot.dialog.complete")),
                    )
                    .into_any_element();
                let footer = div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(
                        mumo_button(
                            "snapshot-dialog-done",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(ui_text!("settings.snapshot.dialog.done"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_snapshot_download_dialog();
                            cx.notify();
                        })),
                    )
                    .into_any_element();
                (body, footer)
            }
            DownloadPhase::Error(_) => {
                let body = div()
                    .text_size(px(14.))
                    .child(ui_text!("settings.snapshot.dialog.failed"))
                    .into_any_element();
                let footer = div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        mumo_button(
                            "snapshot-dialog-error-close",
                            ButtonVariant::Outline,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(ui_text!("settings.snapshot.dialog.close"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_snapshot_download_dialog();
                            cx.notify();
                        })),
                    )
                    .child(
                        mumo_button(
                            "snapshot-dialog-retry",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(icon(I::ArrowClockwise, 16.))
                        .child(ui_text!("settings.snapshot.dialog.retry"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.begin_dialog_download(cx);
                        })),
                    )
                    .into_any_element();
                (body, footer)
            }
        };

        let content = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .child(header)
            .child(body)
            .child(footer);

        Some(
            mumo_dialog(
                "snapshot-ocr-dialog",
                true,
                DialogSize::Center,
                &p,
                scheme,
                content,
            )
            .max_width(440.0)
            .on_dismiss(cx.listener(|this, _, _, cx| {
                if !this.snapshot_ui.is_download_active() {
                    this.close_snapshot_download_dialog();
                    cx.notify();
                }
            }))
            .into_any_element(),
        )
    }
}
