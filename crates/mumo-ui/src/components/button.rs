use std::time::{Duration, Instant};

use gpui_kit::{
    App, ElementId, FontWeight, HoverListenerMode, Hsla, InteractiveElement, ParentElement, Rgba,
    SharedString, StatefulInteractiveElement as _, Styled, Window, base::Button,
    prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::theme::{Oklch, ThemePalette};

use crate::{
    assets::{PhosphorIcon, PhosphorWeight, icon_weighted},
    motion::{EASE_OUT, Transition, hover_bg, hover_strong_bg, mix, mix_color_oklch, rgba_alpha},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    #[default]
    Default,
    Outline,
    Secondary,
    Ghost,
    Destructive,
    Link,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ButtonSize {
    #[default]
    Default,
    Xs,
    Sm,
    Lg,
    Icon,
    IconXs,
    IconSm,
    IconLg,
}

fn is_dark_palette(palette: &ThemePalette) -> bool {
    Oklch::from_color(palette.background).l < 0.5
}

/// Build a `base-maia` styled accessible `gpui_kit::base::Button` (`rounded-full`).
pub fn mumo_button(
    id: impl Into<ElementId>,
    variant: ButtonVariant,
    size: ButtonSize,
    palette: &ThemePalette,
) -> Button {
    let mut btn = Button::new(id)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded_full()
        .font_weight(FontWeight::MEDIUM);

    btn = match size {
        ButtonSize::Default => btn.h(px(36.)).px(px(12.)).gap(px(6.)).text_size(px(14.)),
        ButtonSize::Xs => btn.h(px(24.)).px(px(10.)).gap(px(4.)).text_size(px(12.)),
        ButtonSize::Sm => btn.h(px(32.)).px(px(12.)).gap(px(4.)).text_size(px(14.)),
        ButtonSize::Lg => btn.h(px(40.)).px(px(16.)).gap(px(6.)).text_size(px(14.)),
        ButtonSize::Icon => btn.w(px(36.)).h(px(36.)).text_size(px(16.)),
        ButtonSize::IconXs => btn.w(px(24.)).h(px(24.)).text_size(px(12.)),
        ButtonSize::IconSm => btn.w(px(32.)).h(px(32.)).text_size(px(16.)),
        ButtonSize::IconLg => btn.w(px(40.)).h(px(40.)).text_size(px(16.)),
    };

    let fg: Hsla = rgb(palette.foreground.rgb()).into();
    let muted_fg: Hsla = rgb(palette.muted_foreground.rgb()).into();
    let dark = is_dark_palette(palette);
    let btn = btn.cursor_pointer().styles(move |s| {
        s.disabled(move |d| {
            d.opacity(0.38)
                .cursor_default()
                .when(matches!(variant, ButtonVariant::Ghost), |d| {
                    d.text_color(muted_fg)
                })
        })
    });

    match variant {
        ButtonVariant::Default => {
            let bg: Hsla = rgb(palette.primary.rgb()).into();
            let hover: Hsla = rgb(palette.primary_hover.rgb()).into();
            btn.bg(bg)
                .text_color(rgb(palette.primary_foreground.rgb()))
                .hover(move |style| style.bg(hover))
        }
        ButtonVariant::Outline => {
            let bg = rgba_alpha(palette.input_background, 0.62);
            let hover: Hsla = rgb(mix_color_oklch(
                palette.input_background,
                palette.foreground,
                palette.hover_strong_alpha,
            )
            .rgb())
            .into();
            btn.border_1()
                .border_color(rgb(palette.border.rgb()))
                .bg(bg)
                .text_color(fg)
                .hover(move |style| style.bg(hover))
        }
        ButtonVariant::Secondary => {
            let bg: Hsla = rgb(palette.secondary.rgb()).into();
            let hover: Hsla = rgb(palette.secondary_hover.rgb()).into();
            btn.bg(bg)
                .text_color(rgb(palette.secondary_foreground.rgb()))
                .hover(move |style| style.bg(hover))
        }
        ButtonVariant::Ghost => {
            let hover = hover_bg(palette);
            let active = hover_strong_bg(palette);
            btn.hover(move |style| style.bg(hover).text_color(fg))
                .active(move |style| style.bg(active).text_color(fg))
        }
        ButtonVariant::Destructive => {
            let (idle_a, hover_a) = if dark { (0.20, 0.30) } else { (0.10, 0.20) };
            let bg = rgba_alpha(palette.destructive, idle_a);
            let hover = rgba_alpha(palette.destructive, hover_a);
            btn.bg(bg)
                .text_color(rgb(palette.destructive.rgb()))
                .hover(move |style| style.bg(hover))
        }
        ButtonVariant::Link => btn
            .text_color(rgb(palette.primary.rgb()))
            .hover(|style| style.underline()),
    }
}

const ROW_HOVER_DURATION: Duration = Duration::from_millis(150);

/// A full-width button whose hover colors match the reference settings rows.
pub(crate) fn row_button(
    id: impl Into<ElementId>,
    resting_bg: Hsla,
    resting_fg: Hsla,
    palette: &ThemePalette,
    window: &mut Window,
    cx: &mut App,
) -> Button {
    let id = id.into();
    let state = window.use_keyed_state(super::keyed_id("row-hover", &id), cx, |_, _| {
        Transition::new([0.])
    });
    let duration = if cx.reduce_motion() {
        Duration::ZERO
    } else {
        ROW_HOVER_DURATION
    };
    let ([factor], running) = state.read(cx).sample(Instant::now(), duration, EASE_OUT);
    if running {
        window.request_animation_frame();
    }
    let view = window.current_view();
    Button::new(id)
        .cursor_pointer()
        .styles(|s| s.disabled(|d| d.opacity(0.45).cursor_default()))
        .bg(interpolate_color(resting_bg, hover_bg(palette), factor))
        .text_color(interpolate_color(
            resting_fg,
            rgb(palette.foreground.rgb()).into(),
            factor,
        ))
        .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
        .on_hover(move |&hovered, _, cx| {
            let changed = state.update(cx, |transition, _| {
                transition.retarget(
                    [if hovered { 1. } else { 0. }],
                    Instant::now(),
                    duration,
                    EASE_OUT,
                )
            });
            if changed {
                cx.notify(view);
            }
        })
}

fn interpolate_color(from: Hsla, to: Hsla, factor: f32) -> Hsla {
    let from = from.to_rgb();
    let to = to.to_rgb();
    let alpha = mix(from.a, to.a, factor);
    if alpha == 0. {
        return Hsla::transparent_black();
    }
    let channel = |a, b| mix(a * from.a, b * to.a, factor) / alpha;
    Rgba {
        r: channel(from.r, to.r),
        g: channel(from.g, to.g),
        b: channel(from.b, to.b),
        a: alpha,
    }
    .into()
}

/// Build an icon-only ghost pill button with `accessibility_label` wired for screen readers.
pub fn mumo_icon_button(
    id: impl Into<ElementId>,
    symbol: PhosphorIcon,
    label: impl Into<SharedString>,
    size: ButtonSize,
    palette: &ThemePalette,
) -> Button {
    let icon_px = match size {
        ButtonSize::IconXs => 12.0,
        ButtonSize::IconSm | ButtonSize::Icon | ButtonSize::IconLg => 16.0,
        _ => 16.0,
    };
    mumo_button(id, ButtonVariant::Ghost, size, palette)
        .accessibility_label(label)
        .child(icon_weighted(symbol, icon_px, PhosphorWeight::Regular))
}

/// Toggle pill button used in composer pickers, table actions, and inline toolbars.
pub fn mumo_toggle_button(
    id: impl Into<ElementId>,
    active: bool,
    size: ButtonSize,
    palette: &ThemePalette,
) -> Button {
    let btn = mumo_button(id, ButtonVariant::Ghost, size, palette);
    let accent = rgba_alpha(palette.primary, 0.16);
    btn.when(active, |b| {
        b.bg(accent).text_color(rgb(palette.primary.rgb()))
    })
}
