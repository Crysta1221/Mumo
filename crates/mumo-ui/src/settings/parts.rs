use crate::components::SmoothScrollExt;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window,
    base::Scrollbar, div, img, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{byok::types::ProviderKind, theme::ThemePalette};

use crate::{
    assets::{PhosphorIcon as I, color_logo_image, icon, mono_logo_svg},
    components::{ButtonSize, mumo_icon_button, with_tooltip},
    motion::rgba_alpha,
};

pub(crate) const SETTINGS_CARD_RADIUS: f32 = 18.;

pub fn surface_border(palette: &ThemePalette) -> Hsla {
    rgba_alpha(palette.border, 0.72)
}

/// Group container matching `backup/src/features/settings/settings-parts.tsx` (`GROUP_SURFACE`).
pub fn group_surface(palette: &ThemePalette) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(SETTINGS_CARD_RADIUS))
        .border_1()
        .border_color(rgb(palette.border.rgb()))
        .bg(rgba_alpha(palette.muted, 0.50))
        .overflow_hidden()
}

/// A heading with room for actions above a group of settings.
pub fn section_heading() -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(12.))
}

pub fn settings_group(heading: impl IntoElement, card: Div) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(heading)
        .child(card)
}

/// A settings row with an optional top divider.
pub fn group_row(palette: &ThemePalette, top_divider: bool) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .min_h(px(64.))
        .gap(px(12.))
        .px(px(16.))
        .py(px(12.))
        .when(top_divider, |row| {
            row.border_t_1().border_color(rgb(palette.border.rgb()))
        })
}

pub fn row_copy(
    label: impl Into<SharedString>,
    description: Option<&str>,
    palette: &ThemePalette,
) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(palette.foreground.rgb()))
                .child(label.into()),
        )
        .when_some(description.filter(|d| !d.is_empty()), |col, desc| {
            col.child(
                div()
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(rgb(palette.muted_foreground.rgb()))
                    .child(SharedString::from(desc.to_owned())),
            )
        })
}

pub fn field_label(label: impl Into<SharedString>, palette: &ThemePalette) -> Div {
    div()
        .text_size(px(12.))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(palette.muted_foreground.rgb()))
        .child(label.into())
}

pub fn input_shell(palette: &ThemePalette, child: impl IntoElement) -> Div {
    div()
        .w_full()
        .min_w_0()
        .rounded_full()
        .border_1()
        .border_color(rgba_alpha(palette.input, 0.48))
        .bg(rgb(palette.input_background.rgb()))
        .px(px(12.))
        .py(px(7.))
        .child(child)
}

pub fn empty_note(text: impl Into<SharedString>, palette: &ThemePalette) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(10.))
        .px(px(24.))
        .py(px(28.))
        .text_center()
        .text_size(px(14.))
        .text_color(rgb(palette.muted_foreground.rgb()))
        .child(icon(I::Info, 32.))
        .child(div().max_w(px(480.)).child(text.into()))
}

pub fn back_button(
    id: impl Into<ElementId>,
    disabled: bool,
    palette: &ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    with_tooltip(
        mumo_icon_button(
            id,
            I::ArrowLeft,
            ui_text!("common.back"),
            ButtonSize::IconSm,
            palette,
        )
        .disabled(disabled)
        .on_click(on_click),
        "settings-back-tip",
        ui_text!("common.back"),
        palette,
    )
    .into_any_element()
}

/// Standard settings subpage frame matching `SettingsSubpage` in `backup/src/features/settings/settings-parts.tsx`.
pub fn settings_subpage(
    id: impl Into<ElementId>,
    header_content: AnyElement,
    scroll: &ScrollHandle,
    body_children: Vec<AnyElement>,
    footer: Option<AnyElement>,
) -> AnyElement {
    let body = div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .id("settings-subpage-scroll")
                .w_full()
                .h_full()
                .overflow_y_scroll()
                .smooth_scroll(scroll)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(20.))
                        .px(px(24.))
                        .pt(px(12.))
                        .pb(px(24.))
                        .children(body_children),
                ),
        )
        .child(Scrollbar::vertical(scroll));
    settings_subpage_frame(id, header_content, body, footer)
}

pub(super) fn settings_subpage_frame(
    id: impl Into<ElementId>,
    header: AnyElement,
    body: impl IntoElement,
    footer: Option<AnyElement>,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(52.))
                .flex_shrink_0()
                .px(px(24.))
                .pt(px(8.))
                .child(header),
        )
        .child(body)
        .when_some(footer, |root, footer_el| {
            root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .flex_shrink_0()
                    .gap(px(8.))
                    .px(px(24.))
                    .pt(px(12.))
                    .pb(px(24.))
                    .child(footer_el),
            )
        })
        .into_any_element()
}

/// Provider logo matching `backup/src/features/ai/provider-settings/provider-parts.tsx`.
pub fn provider_logo(
    id: &str,
    kind: ProviderKind,
    size_px: f32,
    palette: &ThemePalette,
) -> AnyElement {
    let px_img = (size_px.round() as u32 * 2).max(32);
    let muted: Hsla = rgb(palette.muted_foreground.rgb()).into();
    let fg: Hsla = rgb(palette.foreground.rgb()).into();

    if id == "mumo-local" || kind == ProviderKind::ManagedLocal {
        return div()
            .text_color(fg)
            .child(icon(I::HardDrives, size_px))
            .into_any_element();
    }
    match id {
        "anthropic" => {
            if let Some(image) = color_logo_image("claude-color", px_img) {
                return img(image)
                    .w(px(size_px))
                    .h(px(size_px))
                    .flex_shrink_0()
                    .into_any_element();
            }
        }
        "gemini" => {
            if let Some(image) = color_logo_image("gemini-color", px_img) {
                return img(image)
                    .w(px(size_px))
                    .h(px(size_px))
                    .flex_shrink_0()
                    .into_any_element();
            }
        }
        "openai" => {
            return mono_logo_svg("logos/openai.svg", size_px, fg).into_any_element();
        }
        "groq" => {
            return mono_logo_svg("logos/groq.svg", size_px, fg).into_any_element();
        }
        "xai" => {
            return mono_logo_svg("logos/xai.svg", size_px, fg).into_any_element();
        }
        "ollama" => {
            return mono_logo_svg("logos/ollama.svg", size_px, fg).into_any_element();
        }
        "lmstudio" => {
            return div()
                .text_color(fg)
                .child(icon(I::TerminalWindow, size_px))
                .into_any_element();
        }
        "gateway" => {
            return div()
                .text_color(muted)
                .child(icon(I::Globe, size_px))
                .into_any_element();
        }
        _ => {}
    }

    match kind {
        ProviderKind::Openai => mono_logo_svg("logos/openai.svg", size_px, fg).into_any_element(),
        ProviderKind::Anthropic => color_logo_image("claude-color", px_img)
            .map(|image| {
                img(image)
                    .w(px(size_px))
                    .h(px(size_px))
                    .flex_shrink_0()
                    .into_any_element()
            })
            .unwrap_or_else(|| {
                div()
                    .text_color(muted)
                    .child(icon(I::Plug, size_px))
                    .into_any_element()
            }),
        ProviderKind::Gemini => color_logo_image("gemini-color", px_img)
            .map(|image| {
                img(image)
                    .w(px(size_px))
                    .h(px(size_px))
                    .flex_shrink_0()
                    .into_any_element()
            })
            .unwrap_or_else(|| {
                div()
                    .text_color(muted)
                    .child(icon(I::Plug, size_px))
                    .into_any_element()
            }),
        ProviderKind::Groq => mono_logo_svg("logos/groq.svg", size_px, fg).into_any_element(),
        ProviderKind::Xai => mono_logo_svg("logos/xai.svg", size_px, fg).into_any_element(),
        ProviderKind::Ollama => mono_logo_svg("logos/ollama.svg", size_px, fg).into_any_element(),
        ProviderKind::OpenaiCompat | ProviderKind::AnthropicCompat => div()
            .text_color(muted)
            .child(icon(I::Globe, size_px))
            .into_any_element(),
        ProviderKind::ManagedLocal => div()
            .text_color(fg)
            .child(icon(I::HardDrives, size_px))
            .into_any_element(),
    }
}

pub fn logo_tile(id: &str, kind: ProviderKind, palette: &ThemePalette) -> Div {
    div()
        .w(px(32.))
        .h(px(32.))
        .rounded(px(10.))
        .bg(rgb(palette.muted.rgb()))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(provider_logo(id, kind, 18.0, palette))
}
