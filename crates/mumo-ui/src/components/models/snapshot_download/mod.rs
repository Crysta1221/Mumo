mod state;
pub(crate) use state::DownloadPhase;

use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};
use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon, icon_weighted},
    components::{
        ButtonSize, ButtonVariant, DialogSize, mumo_button, mumo_dialog, mumo_icon_button,
        mumo_progress,
    },
    motion::rgba_alpha,
    settings::{format_bytes, snapshot_download_details},
};
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, IntoElement, ParentElement, Styled, div,
    prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::theme::{ColorScheme, ThemePalette};

pub(crate) struct DialogView<'a> {
    pub id: &'static str,
    pub pack_id: &'static str,
    pub title: &'a str,
    pub phase: &'a DownloadPhase,
}

pub(crate) struct DialogActions<V> {
    pub close: fn(&mut V, &mut Context<V>),
    pub start: fn(&mut V, &mut Context<V>),
    pub cancel: fn(&mut V, &mut Context<V>),
    pub error: fn(&mut V, String, &mut Context<V>),
}

pub(crate) fn render_dialog<V: 'static>(
    view: DialogView<'_>,
    actions: DialogActions<V>,
    p: &ThemePalette,
    scheme: ColorScheme,
    cx: &Context<V>,
) -> AnyElement {
    let DialogActions {
        close,
        start,
        cancel,
        error,
    } = actions;
    let header = div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_role(TextRole::SmallHeading)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.foreground.rgb()))
                .child(view.title.to_owned()),
        )
        .when(!matches!(view.phase, DownloadPhase::Active { .. }), |row| {
            row.child(
                mumo_icon_button(
                    "snapshot-download-close",
                    I::X,
                    ui_text!("settings.snapshot.dialog.close"),
                    ButtonSize::IconSm,
                    p,
                )
                .on_click(cx.listener(move |host, _, _, cx| close(host, cx))),
            )
        });
    let dismiss_button = |label, variant| {
        mumo_button("snapshot-download-dismiss", variant, ButtonSize::Default, p)
            .text_label(label)
            .on_click(cx.listener(move |host, _, _, cx| close(host, cx)))
    };
    let start_button = |label, glyph| {
        mumo_button(
            "snapshot-download-start",
            ButtonVariant::Default,
            ButtonSize::Default,
            p,
        )
        .child(icon(glyph, 16.))
        .text_label(label)
        .on_click(cx.listener(move |host, _, _, cx| start(host, cx)))
    };
    let footer = || div().flex().items_center().justify_end().gap(px(8.));
    let (body, footer) = match view.phase {
        DownloadPhase::Confirm => {
            let (body, license_url) = confirmation(view.pack_id, p);
            let license = mumo_button(
                "snapshot-download-license",
                ButtonVariant::Ghost,
                ButtonSize::Sm,
                p,
            )
            .text_color(rgb(p.primary.rgb()))
            .text_label(ui_text!("settings.snapshot.dialog.license"))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.spawn(async move |weak, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { open::that(license_url) })
                        .await;
                    if let Err(cause) = result {
                        let _ = weak.update(cx, |host, cx| error(host, cause.to_string(), cx));
                    }
                })
                .detach();
            }));
            (
                body,
                footer().justify_between().child(license).child(
                    footer()
                        .child(dismiss_button(
                            ui_text!("common.cancel"),
                            ButtonVariant::Outline,
                        ))
                        .child(start_button(
                            ui_text!("settings.snapshot.ocr_row.download"),
                            I::DownloadSimple,
                        )),
                ),
            )
        }
        DownloadPhase::Active {
            phase,
            received,
            total,
            cancelling,
            ..
        } => (
            progress(
                "snapshot-download-progress",
                phase,
                *received,
                *total,
                *cancelling,
                p,
            ),
            footer().child(
                mumo_button(
                    "snapshot-download-abort",
                    ButtonVariant::Outline,
                    ButtonSize::Default,
                    p,
                )
                .disabled(*cancelling)
                .text_label(ui_text!("common.cancel"))
                .on_click(cx.listener(move |host, _, _, cx| cancel(host, cx))),
            ),
        ),
        DownloadPhase::Complete => (
            complete(p).into_any_element(),
            footer().child(dismiss_button(
                ui_text!("settings.snapshot.dialog.done"),
                ButtonVariant::Default,
            )),
        ),
        DownloadPhase::Error(message) => (
            failure(message, p).into_any_element(),
            footer()
                .child(dismiss_button(
                    ui_text!("settings.snapshot.dialog.close"),
                    ButtonVariant::Outline,
                ))
                .child(start_button(
                    ui_text!("settings.snapshot.dialog.retry"),
                    I::ArrowClockwise,
                )),
        ),
    };
    let content = div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .p(px(24.))
        .child(header)
        .child(body)
        .child(footer);
    mumo_dialog(view.id, true, DialogSize::Center, p, scheme, content)
        .max_width(440.)
        .on_dismiss(cx.listener(move |host, _, _, cx| close(host, cx)))
        .into_any_element()
}

fn complete(p: &ThemePalette) -> Div {
    div()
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
                .text_role(TextRole::InteractiveItem)
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.foreground.rgb()))
                .child(ui_text!("settings.snapshot.dialog.complete")),
        )
}

fn failure(message: &str, p: &ThemePalette) -> Div {
    div().flex().flex_col().flex_1().min_h(px(120.)).child(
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
                            .text_role(TextRole::Secondary)
                            .font_weight(FontWeight::MEDIUM)
                            .child(ui_text!("settings.snapshot.dialog.failed")),
                    )
                    .child(div().text_role(TextRole::Helper).child(message.to_owned())),
            ),
    )
}

pub(crate) fn confirmation(pack_id: &str, p: &ThemePalette) -> (AnyElement, &'static str) {
    let (intro, item_label, license_url) = snapshot_download_details(pack_id);
    let body = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(120.))
        .gap(px(12.))
        .text_role(TextRole::Secondary)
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
                .text_role(TextRole::Secondary)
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
                    .text_role(TextRole::Helper)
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
