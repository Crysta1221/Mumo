use super::*;
impl OnboardingView {
    pub(in super::super) fn render_snapshot_dialog(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dialog = self.snapshot_dialog.as_ref()?;
        let p = self.palette;
        let scheme = self.scheme;
        let active = self.is_snapshot_download_active();

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.foreground.rgb()))
                    .child(SharedString::from(dialog.title.clone())),
            )
            .when(!active, |hdr| {
                hdr.child(
                    mumo_icon_button(
                        "ob-dlg-close-x",
                        I::X,
                        ui_text!("settings.snapshot.dialog.close"),
                        ButtonSize::IconSm,
                        &p,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.snapshot_dialog = None;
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
                        mumo_button("ob-dlg-license", ButtonVariant::Ghost, ButtonSize::Sm, &p)
                            .text_color(rgb(p.primary.rgb()))
                            .child(ui_text!("settings.snapshot.dialog.license"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Err(error) = open::that(license_url) {
                                    this.show_error(error.to_string(), cx);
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
                                    "ob-dlg-cancel",
                                    ButtonVariant::Outline,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(ui_text!("common.cancel"))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.snapshot_dialog = None;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                mumo_button(
                                    "ob-dlg-start",
                                    ButtonVariant::Default,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(icon(I::DownloadSimple, 16.))
                                .child(ui_text!("settings.snapshot.ocr_row.label_5"))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.begin_snapshot_download(cx);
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
                    "ob-dlg-progress",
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
                            "ob-dlg-abort",
                            ButtonVariant::Outline,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(*cancelling)
                        .child(ui_text!("common.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_snapshot_download(cx);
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
                            "ob-dlg-done",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(ui_text!("settings.snapshot.dialog.done"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.snapshot_dialog = None;
                            cx.notify();
                        })),
                    )
                    .into_any_element();
                (body, footer)
            }
            DownloadPhase::Error(err) => {
                let body = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(120.))
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(10.))
                            .p(px(12.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(rgba_alpha(p.destructive, 0.35))
                            .bg(rgba_alpha(p.destructive, 0.08))
                            .text_color(rgb(p.destructive.rgb()))
                            .child(icon(I::WarningCircle, 18.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(ui_text!("settings.snapshot.dialog.failed")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(18.))
                                            .child(SharedString::from(err.clone())),
                                    ),
                            ),
                    )
                    .into_any_element();
                let footer = div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        mumo_button(
                            "ob-dlg-err-close",
                            ButtonVariant::Outline,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(ui_text!("settings.snapshot.dialog.close"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.snapshot_dialog = None;
                            cx.notify();
                        })),
                    )
                    .child(
                        mumo_button(
                            "ob-dlg-retry",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(ui_text!("settings.snapshot.dialog.retry"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.begin_snapshot_download(cx);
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
            .p(px(20.))
            .child(header)
            .child(body)
            .child(footer);

        Some(
            mumo_dialog(
                "ob-snapshot-dialog",
                true,
                DialogSize::Center,
                &p,
                scheme,
                content,
            )
            .on_dismiss(cx.listener(move |this, _, _, cx| {
                if !active {
                    this.snapshot_dialog = None;
                    cx.notify();
                }
            }))
            .into_any_element(),
        )
    }
}
