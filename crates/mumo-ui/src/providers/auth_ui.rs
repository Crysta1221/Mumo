use super::presets::ApiKeyGuide;
use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};
use crate::{
    assets::{PhosphorIcon as I, icon, mono_logo_svg},
    components::{ButtonSize, ButtonVariant, mumo_button, reveal::reveal_lazy},
    motion::rgba_alpha,
    settings::parts::{group_row, group_surface},
};
use gpui_kit::{
    AnyElement, App, ClickEvent, FontWeight, IntoElement, ParentElement, SharedString, Styled,
    Window, div, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{byok::types::CHATGPT_USAGE_SETTINGS_URL, theme::ThemePalette};

/// Renders the direct API key creation link and a collapsed-by-default "取得手順" disclosure.
pub(crate) fn render_api_key_guide(
    id_prefix: &'static str,
    guide: ApiKeyGuide,
    open: bool,
    busy: bool,
    p: &ThemePalette,
    on_toggle: impl Fn(&(), &mut Window, &mut App) + 'static,
    on_open_error: impl Fn(String, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let palette = *p;
    let url = guide.url;
    let steps = reveal_lazy(
        SharedString::from(format!("{id_prefix}-key-guide-reveal")),
        open,
        move |_, _| {
            let step1 = if guide.is_gemini {
                ui_text!("settings.providers.api_key_guide.open_gemini_console").to_owned()
            } else {
                ui_fmt!(
                    "settings.providers.api_key_guide.open_service_console",
                    service = guide.service_name
                )
            };
            let step2 = if guide.is_gemini {
                ui_text!("settings.providers.api_key_guide.create_gemini_key")
            } else {
                ui_text!("settings.providers.api_key_guide.create_service_key")
            };
            let step3 = ui_text!("settings.providers.api_key_guide.paste_into_mumo");
            let steps = [SharedString::from(step1), step2.into(), step3.into()];
            group_surface(&palette)
                .p(px(12.))
                .children(steps.into_iter().enumerate().map(|(index, text)| {
                    div()
                        .flex()
                        .items_stretch()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .size(px(22.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .bg(rgba_alpha(palette.primary, 0.12))
                                        .text_color(rgb(palette.primary.rgb()))
                                        .text_role(TextRole::ControlCompact)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child((index + 1).to_string()),
                                )
                                .when(index < 2, |rail| {
                                    rail.child(
                                        div()
                                            .w(px(1.))
                                            .min_h(px(12.))
                                            .flex_1()
                                            .bg(rgb(palette.border.rgb())),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_role(TextRole::Secondary)
                                .text_color(rgb(palette.foreground.rgb()))
                                .child(text),
                        )
                }))
                .into_any_element()
        },
    );

    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(8.))
                .child(
                    mumo_button(
                        SharedString::from(format!("{id_prefix}-key-create-link")),
                        ButtonVariant::Outline,
                        ButtonSize::Sm,
                        p,
                    )
                    .px(px(10.))
                    .disabled(busy)
                    .child(icon(I::ArrowSquareOut, 14.))
                    .text_label((guide.create_label)())
                    .on_click(move |_, window, cx| {
                        if let Err(err) = open::that(url) {
                            on_open_error(
                                ui_fmt!("settings.providers.api_key_guide.open_error", err = err),
                                window,
                                cx,
                            );
                        }
                    }),
                )
                .child(
                    mumo_button(
                        SharedString::from(format!("{id_prefix}-key-guide-toggle")),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        p,
                    )
                    .px(px(10.))
                    .child(icon(if open { I::CaretDown } else { I::CaretRight }, 13.))
                    .text_label(ui_text!("settings.providers.api_key_guide.toggle"))
                    .disclosure(open, busy, on_toggle),
                ),
        )
        .child(steps)
        .into_any_element()
}

/// Official-style Sign in with ChatGPT button using the OpenAI mark instead of a generic globe icon.
pub(crate) fn render_chatgpt_sign_in_button(
    id: &'static str,
    connected: bool,
    signing_in: bool,
    busy: bool,
    p: &ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let variant = if connected {
        ButtonVariant::Outline
    } else {
        ButtonVariant::Default
    };
    let icon_color = if connected {
        rgb(p.foreground.rgb()).into()
    } else {
        rgb(p.primary_foreground.rgb()).into()
    };
    let label = if signing_in {
        ui_text!("settings.providers.oauth.signing_in")
    } else if connected {
        ui_text!("settings.providers.oauth.re_sign_in")
    } else {
        ui_text!("settings.providers.oauth.sign_in")
    };
    mumo_button(id, variant, ButtonSize::Default, p)
        .disabled(busy)
        .gap(px(8.))
        .child(mono_logo_svg("logos/openai.svg", 16., icon_color))
        .text_label(label)
        .on_click(on_click)
        .into_any_element()
}

pub(crate) fn render_chatgpt_welcome(
    palette: &ThemePalette,
    scheme: mumo_core::theme::ColorScheme,
    dismiss: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> AnyElement {
    use crate::components::{DialogSize, mumo_dialog};
    let close = std::rc::Rc::new(dismiss);
    let click = close.clone();
    let content = div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .p(px(24.))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_role(TextRole::SmallHeading)
                .child(ui_text!("settings.providers.oauth.welcome_title")),
        )
        .child(
            div()
                .text_role(TextRole::UiBody)
                .child(ui_text!("settings.providers.oauth.welcome_body")),
        )
        .child(
            div().flex().justify_end().child(
                mumo_button(
                    "chatgpt-welcome-ok",
                    ButtonVariant::Default,
                    ButtonSize::Default,
                    palette,
                )
                .text_label(ui_text!("settings.providers.oauth.welcome_done"))
                .on_click(move |_, window, cx| click(&(), window, cx)),
            ),
        );
    mumo_dialog(
        "chatgpt-welcome",
        true,
        DialogSize::Center,
        palette,
        scheme,
        content,
    )
    .max_width(420.)
    .on_dismiss(move |_, window, cx| close(&(), window, cx))
    .into_any_element()
}

/// Displays ChatGPT plan usage info (or usage-limit guidance) with a direct link to ChatGPT usage settings.
pub(crate) fn render_chatgpt_usage_banner(
    id_prefix: &'static str,
    limit_reached: bool,
    p: &ThemePalette,
    on_open_error: impl Fn(String, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let message = if limit_reached {
        ui_text!("settings.providers.oauth.limit_reached_guidance")
    } else {
        ui_text!("settings.models.chatgpt_usage.notice")
    };

    let row = group_row(p, false)
        .flex_wrap()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .flex_1()
                .min_w(px(180.))
                .when(limit_reached, |row| {
                    row.child(
                        div()
                            .text_color(rgb(p.status.warn.color.rgb()))
                            .child(icon(I::WarningCircle, 16.)),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_role(TextRole::Helper)
                        .text_color(rgb(p.foreground.rgb()))
                        .child(message),
                ),
        )
        .child(
            mumo_button(
                SharedString::from(format!("{id_prefix}-chatgpt-usage-link")),
                if limit_reached {
                    ButtonVariant::Default
                } else {
                    ButtonVariant::Outline
                },
                ButtonSize::Default,
                p,
            )
            .child(icon(I::ArrowSquareOut, 16.))
            .text_label(ui_text!("settings.providers.oauth.manage_usage"))
            .on_click(move |_, window, cx| {
                if let Err(err) = open::that(CHATGPT_USAGE_SETTINGS_URL) {
                    on_open_error(
                        ui_fmt!("settings.providers.oauth.open_usage_error", err = err),
                        window,
                        cx,
                    );
                }
            }),
        );

    group_surface(p)
        .when(limit_reached, |card| {
            card.border_color(rgba_alpha(p.status.warn.color, 0.45))
                .bg(rgba_alpha(
                    p.status.warn.color,
                    p.status.warn.background_alpha,
                ))
        })
        .child(row)
        .into_any_element()
}

pub(crate) fn oauth_status_card(
    p: &ThemePalette,
    email: Option<&str>,
    retry_hint: Option<&'static str>,
) -> gpui_kit::Div {
    let status_text = if let Some(email) = email.filter(|e| !e.is_empty()) {
        ui_fmt!("settings.providers.oauth.connected_as", email = email)
    } else {
        ui_text!("settings.providers.oauth.connected").to_owned()
    };
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(16.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_role(TextRole::Secondary)
                .text_color(rgb(p.primary.rgb()))
                .child(icon(I::CheckCircle, 16.).flex_shrink_0().mt(px(2.)))
                .child(div().min_w_0().child(SharedString::from(status_text))),
        )
        .when_some(retry_hint, |card, hint| {
            card.child(
                div()
                    .text_role(TextRole::Helper)
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(hint),
            )
        })
}
