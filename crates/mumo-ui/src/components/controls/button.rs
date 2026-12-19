use crate::typography::{TextRole, TextRoleExt};
use std::time::{Duration, Instant};

use gpui_kit::{
    App, ElementId, FontWeight, HoverListenerMode, Hsla, InteractiveElement, ParentElement, Rgba,
    SharedString, StatefulInteractiveElement as _, Styled, Window, base::Button,
    prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::theme::ThemePalette;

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

/// Shared names and actions for native buttons.
pub(crate) trait ButtonLabelExt {
    fn text_label(self, label: impl Into<SharedString>) -> Self;
    fn popover_trigger(self, open: bool, focus: gpui_kit::FocusHandle) -> Self;
    fn disclosure(
        self,
        open: bool,
        disabled: bool,
        toggle: impl Fn(&(), &mut Window, &mut App) + 'static,
    ) -> Self;
}

impl ButtonLabelExt for Button {
    fn popover_trigger(self, open: bool, focus: gpui_kit::FocusHandle) -> Self {
        // Use the same action as Enter and Space on the parent popover.
        self.track_focus(&focus).aria_expanded(open).on_a11y_action(
            disclosure_action(open),
            move |_, window, cx| {
                focus.focus(window, cx);
                focus.dispatch_action(
                    &gpui_kit::base::actions::Confirm { secondary: false },
                    window,
                    cx,
                );
            },
        )
    }

    fn text_label(self, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        self.accessibility_label(label.clone()).child(label)
    }

    fn disclosure(
        self,
        open: bool,
        disabled: bool,
        toggle: impl Fn(&(), &mut Window, &mut App) + 'static,
    ) -> Self {
        let button = self.aria_expanded(open).disabled(disabled);
        if disabled {
            return button;
        }
        let toggle = std::rc::Rc::new(toggle);
        let accessible = toggle.clone();
        button
            .on_a11y_action(disclosure_action(open), move |_, window, cx| {
                accessible(&(), window, cx);
            })
            .on_click(move |_, window, cx| toggle(&(), window, cx))
    }
}

fn disclosure_action(open: bool) -> gpui_kit::AccessibleAction {
    if open {
        gpui_kit::AccessibleAction::Collapse
    } else {
        gpui_kit::AccessibleAction::Expand
    }
}

const TEXT_BUTTON_PADDING_X: f32 = 16.;

pub(crate) const DEFAULT_BUTTON_HEIGHT: f32 = 36.;

/// Build a `base-maia` styled accessible `gpui_kit::base::Button` (`rounded-full`).
pub fn mumo_button(
    id: impl Into<ElementId>,
    variant: ButtonVariant,
    size: ButtonSize,
    palette: &ThemePalette,
) -> Button {
    let ring = rgb(palette.ring.rgb()).into();
    let mut btn = Button::new(id)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded_full()
        .focus_visible(move |style| {
            style.shadow(vec![gpui_kit::BoxShadow {
                color: ring,
                offset: Default::default(),
                blur_radius: px(0.),
                spread_radius: px(2.),
                inset: false,
            }])
        })
        .font_weight(FontWeight::MEDIUM);

    btn = match size {
        ButtonSize::Default => btn
            .h(px(DEFAULT_BUTTON_HEIGHT))
            .px(px(TEXT_BUTTON_PADDING_X))
            .gap(px(6.))
            .text_role(TextRole::Control),
        ButtonSize::Xs => btn
            .h(px(24.))
            .px(px(TEXT_BUTTON_PADDING_X))
            .gap(px(4.))
            .text_role(TextRole::ControlCompact),
        ButtonSize::Sm => btn
            .h(px(32.))
            .px(px(TEXT_BUTTON_PADDING_X))
            .gap(px(4.))
            .text_role(TextRole::Control),
        ButtonSize::Lg => btn
            .h(px(40.))
            .px(px(TEXT_BUTTON_PADDING_X))
            .gap(px(6.))
            .text_role(TextRole::Control),
        ButtonSize::Icon => btn.w(px(36.)).h(px(36.)).text_size(px(16.)),
        ButtonSize::IconXs => btn.w(px(24.)).h(px(24.)).text_size(px(12.)),
        ButtonSize::IconSm => btn.w(px(32.)).h(px(32.)).text_size(px(16.)),
        ButtonSize::IconLg => btn.w(px(40.)).h(px(40.)).text_size(px(16.)),
    };

    let fg: Hsla = rgb(palette.foreground.rgb()).into();
    let muted_fg: Hsla = rgb(palette.muted_foreground.rgb()).into();
    let dark = palette.is_dark();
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
    let state =
        window.use_keyed_state(crate::components::keyed_id("row-hover", &id), cx, |_, _| {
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
