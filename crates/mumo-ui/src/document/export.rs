use crate::components::button::ButtonLabelExt as _;
use std::path::Path;

use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, Styled, Window, div, px, rgb,
};
use mumo_core::{document::save_pdf, theme::ColorScheme};
use tokio_util::sync::CancellationToken;

use crate::{
    components::{
        ButtonSize, ButtonVariant, DialogSize, ToastTone, mumo_button, mumo_dialog, mumo_progress,
    },
    typography::{TextRole, TextRoleExt},
};

use super::DocumentView;

impl DocumentView {
    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.save.is_some() {
            return;
        }
        let stem = Path::new(&self.filename)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("document");
        let name = format!("{stem}.translated.pdf");
        let start = std::env::current_dir().unwrap_or_default();
        let ask = cx.prompt_for_new_path(&start, Some(&name));
        let pdf = self.pdf.clone();
        let reply = self.reply.clone();
        let runtime = self.runtime.clone();
        let token = CancellationToken::new();
        self.save = Some(token.clone());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let Some(mut path) = ask
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?
                else {
                    return Ok(None);
                };
                if path.extension().is_none() {
                    path.set_extension("pdf");
                }
                let (progress, mut updates) = tokio::sync::mpsc::unbounded_channel();
                let task = runtime.spawn_blocking(move || {
                    let exported = pdf.export(&reply, &token, |done, total| {
                        let _ = progress.send((done, total));
                    });
                    if token.is_cancelled() {
                        return Ok(None);
                    }
                    let bytes = exported.map_err(|error| error.to_string())?;
                    save_pdf(&path, &bytes).map_err(|error| error.to_string())?;
                    Ok::<_, String>(Some(ui_text!("pdf.export.export_succeeded").into()))
                });
                while let Some(progress) = updates.recv().await {
                    let _ = this.update_in(cx, |this, _, cx| {
                        this.save_progress = Some(progress);
                        cx.notify();
                    });
                }
                task.await.map_err(|e| e.to_string())?
            }
            .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.save = None;
                this.save_progress = None;
                match result {
                    Ok(Some(message)) => this.show_toast(message, ToastTone::Success, cx),
                    Err(error) => this.show_toast(error, ToastTone::Error, cx),
                    Ok(None) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn cancel_export(&self, cx: &mut Context<Self>) {
        if let Some(token) = &self.save {
            token.cancel();
            cx.notify();
        }
    }

    pub(super) fn export_dialog(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let (done, total) = self.save_progress?;
        let cancelling = self
            .save
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled);
        let progress = done as f32 / total.max(1) as f32;
        let palette = &self.palette;
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(24.))
            .child(
                div()
                    .text_role(TextRole::SmallHeading)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ui_text!("pdf.export.dialog_title")),
            )
            .child(
                div()
                    .text_color(rgb(palette.muted_foreground.rgb()))
                    .child(if cancelling {
                        ui_text!("pdf.export.cancelling").into()
                    } else {
                        ui_fmt!("pdf.export.page_progress",
                            done = done,
                            total = total
                        )
                    }),
            )
            .child(mumo_progress(
                "pdf-export-progress",
                Some(progress),
                palette,
            ))
            .child(
                div()
                    .text_role(TextRole::Helper)
                    .text_right()
                    .text_color(rgb(palette.muted_foreground.rgb()))
                    .child(format!("{:.0}%", progress * 100.)),
            )
            .child(
                div().flex().justify_end().child(
                    mumo_button(
                        "pdf-cancel-export",
                        ButtonVariant::Outline,
                        ButtonSize::Default,
                        palette,
                    )
                    .disabled(cancelling)
                    .text_label(ui_text!("common.cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_export(cx))),
                ),
            );
        let scheme = if palette.is_dark() {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        };
        Some(
            mumo_dialog(
                "pdf-export-dialog",
                true,
                DialogSize::Center,
                palette,
                scheme,
                body,
            )
            .max_width(384.)
            .on_dismiss(cx.listener(|this, _, _, cx| this.cancel_export(cx)))
            .into_any_element(),
        )
    }
}
