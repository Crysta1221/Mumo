use crate::{
    components::mumo_progress,
    settings::{format_bytes, snapshot_download_details},
};
use gpui_kit::{
    AnyElement, FontWeight, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::theme::ThemePalette;

pub(crate) fn confirmation(pack_id: &str, p: &ThemePalette) -> (AnyElement, &'static str) {
    let (intro, item_label, license_url) = snapshot_download_details(pack_id);
    let body = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(120.))
        .gap(px(12.))
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(rgb(p.muted_foreground.rgb()))
        .child(intro)
        .child(
            div()
                .pl(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.foreground.rgb()))
                .child(item_label),
        )
        .child(ui_text!("settings.snapshot.dialog.confirm_retention"))
        .into_any_element();
    (body, license_url)
}

pub(crate) fn progress(
    id: &'static str,
    phase: &str,
    received: u64,
    total: u64,
    cancelling: bool,
    p: &ThemePalette,
) -> AnyElement {
    let fraction = (total > 0).then(|| (received as f32 / total as f32).min(1.0));
    let percent = fraction.map(|f| (f * 100.0).round().min(100.0) as u32);
    let status_label = if cancelling {
        ui_text!("settings.snapshot.dialog.cancelling").to_owned()
    } else if phase == "prepare" {
        ui_text!("settings.snapshot.dialog.prepare").to_owned()
    } else {
        let base_label = if phase == "verify" {
            ui_text!("settings.snapshot.dialog.verifying")
        } else {
            ui_text!("settings.snapshot.dialog.downloading")
        };
        match percent {
            Some(pct) => format!("{base_label} · {pct}%"),
            None => base_label.to_owned(),
        }
    };

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(140.))
        .items_center()
        .justify_center()
        .gap(px(12.))
        .child(
            div()
                .text_size(px(13.))
                .text_color(rgb(p.muted_foreground.rgb()))
                .child(status_label),
        )
        .child(
            div()
                .w_full()
                .max_w(px(256.))
                .child(mumo_progress(id, fraction, p).height(6.)),
        )
        .when(total > 0, |col| {
            col.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(format!(
                        "{} / {}",
                        format_bytes(received),
                        format_bytes(total)
                    )),
            )
        })
        .into_any_element()
}
