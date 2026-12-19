use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseDownEvent, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, hsla, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::theme::{ColorScheme, ThemePalette};

use crate::motion::{EASE_OUT, EASE_SETTLE, PresenceState, PresenceTiming, mix, rgba_alpha};

use crate::components::{ButtonSize, ButtonVariant, mumo_button};

/// Keep the backdrop painted while excluding its entire subtree from assistive navigation.
pub(crate) fn hide_modal_background<T: StatefulInteractiveElement>(element: T) -> T {
    element
        .role(gpui_kit::Role::Group)
        .a11y_synthetic_children(|tree| tree.parent_node().set_hidden())
}

pub(crate) const SETTINGS_CORNER_RADIUS: f32 = 26.0;
pub(crate) const EXIT_DURATION: Duration = Duration::from_millis(160);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DialogSize {
    #[default]
    Center,
    Command,
    Settings,
    FullscreenBelowTitlebar,
}

type VoidCallback = Box<dyn Fn(&(), &mut Window, &mut App)>;

/// Modal overlay below the Windows titlebar. Clicks on the scrim leave the dialog open.
#[derive(IntoElement)]
pub struct MumoDialog {
    id: ElementId,
    open: bool,
    size: DialogSize,
    palette: ThemePalette,
    scheme: ColorScheme,
    width_px: Option<f32>,
    content: AnyElement,
    on_dismiss: Option<VoidCallback>,
}

pub fn mumo_dialog(
    id: impl Into<ElementId>,
    open: bool,
    size: DialogSize,
    palette: &ThemePalette,
    scheme: ColorScheme,
    content: impl IntoElement,
) -> MumoDialog {
    MumoDialog {
        id: id.into(),
        open,
        size,
        palette: *palette,
        scheme,
        width_px: None,
        content: content.into_any_element(),
        on_dismiss: None,
    }
}

impl MumoDialog {
    pub fn max_width(mut self, width_px: f32) -> Self {
        self.width_px = Some(width_px);
        self
    }

    pub fn on_dismiss(mut self, handler: impl Fn(&(), &mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Box::new(handler));
        self
    }
}

struct DialogAnim {
    panel: PresenceState,
    scrim: PresenceState,
}

impl RenderOnce for MumoDialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let viewport = window.viewport_size();
        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        let (enter, exit, ease) = if reduce_motion {
            (150, 150, EASE_OUT)
        } else if self.size == DialogSize::Command {
            (180, 130, EASE_SETTLE)
        } else {
            (220, 160, EASE_SETTLE)
        };
        let panel_timing = (
            PresenceTiming::new(enter, ease),
            PresenceTiming::new(exit, EASE_OUT),
        );
        let scrim_timing = (
            PresenceTiming::new(200, EASE_OUT),
            PresenceTiming::new(150, EASE_OUT),
        );
        let state = window.use_keyed_state(
            crate::components::keyed_id("mumo-dialog", &self.id),
            cx,
            |_, _| DialogAnim {
                panel: PresenceState::new(false),
                scrim: PresenceState::new(false),
            },
        );
        let (mounted, fraction, backdrop, running) = state.update(cx, |s, _| {
            let (fraction, panel_moving) = s.panel.sample_open(self.open, now, panel_timing, false);
            let (backdrop, scrim_moving) = s.scrim.sample_open(self.open, now, scrim_timing, false);
            (
                s.panel.is_mounted() || s.scrim.is_mounted(),
                fraction,
                backdrop,
                panel_moving || scrim_moving,
            )
        });

        if !mounted {
            return div().into_any_element();
        }
        if running {
            window.request_animation_frame();
        }

        let scrim_max = if self.scheme.is_dark() { 0.55 } else { 0.35 };
        let scrim = hsla(0.0, 0.0, 0.0, scrim_max * backdrop);
        let popover_bg = rgb(self.palette.popover.rgb());
        let ring = rgba_alpha(
            self.palette.foreground,
            if self.scheme.is_dark() { 0.10 } else { 0.05 },
        );
        let dismiss_esc = self.on_dismiss.filter(|_| self.open);

        let mut panel = div()
            .id(crate::components::keyed_id("mumo-dialog-panel", &self.id))
            .flex()
            .flex_col()
            .bg(popover_bg)
            .text_color(rgb(self.palette.popover_foreground.rgb()))
            .border_1()
            .border_color(ring)
            .shadow_2xl()
            .overflow_hidden()
            .opacity(fraction)
            // Keep pointer events inside the panel from reaching the backdrop scrim.
            .on_mouse_down(gpui_kit::MouseButton::Left, |_: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
            })
            .on_click(|_: &ClickEvent, _, cx| {
                cx.stop_propagation();
            });

        let lift = if reduce_motion {
            0.0
        } else {
            mix(6.0, 0.0, fraction)
        };
        let command_lift = if reduce_motion {
            0.0
        } else {
            mix(-10.0, 0.0, fraction)
        };
        let max_width = (viewport.width - px(32.)).max(px(0.));
        panel = match self.size {
            DialogSize::Center => panel
                .w(px(self.width_px.unwrap_or(448.0)))
                .max_w(max_width)
                .max_h((viewport.height - px(88.)).max(px(0.)))
                .rounded(px(26.))
                .relative()
                .top(px(lift)),
            DialogSize::Command => panel
                .w(px(self.width_px.unwrap_or(512.0)))
                .max_w(max_width)
                .max_h(px(520.))
                .rounded(px(26.))
                .relative()
                .top(px(command_lift)),
            DialogSize::Settings => panel
                .w(px(960.))
                .max_w(
                    (viewport.width - px(if viewport.width < px(640.) { 32. } else { 40. }))
                        .max(px(0.)),
                )
                .h(px(672.))
                .max_h((viewport.height - px(72.)).max(px(0.)))
                .rounded(px(SETTINGS_CORNER_RADIUS))
                .relative()
                .top(px(lift)),
            DialogSize::FullscreenBelowTitlebar => panel
                .w_full()
                .h_full()
                .rounded_none()
                .border_0()
                .shadow_none(),
        };
        panel = panel.child(self.content);
        let panel = if self.size == DialogSize::Settings {
            super::popover::settings_scope(panel.into_any_element(), window, cx)
        } else {
            panel.into_any_element()
        };

        let command_top = (f32::from(viewport.height) * 0.12).max(24.0);

        div()
            .id(self.id)
            .role(gpui_kit::Role::Dialog)
            .when(self.size == DialogSize::Settings, |dialog| {
                dialog.aria_label(ui_text!("common.settings"))
            })
            .a11y_synthetic_children(move |tree| {
                if self.open {
                    tree.parent_node().set_modal();
                } else {
                    tree.parent_node().set_hidden();
                }
            })
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .when(matches!(self.size, DialogSize::Command), |root| {
                root.items_start().pt(px(command_top))
            })
            .bg(scrim)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape"
                    && let Some(cb) = &dismiss_esc
                {
                    cb(&(), window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            })
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(panel)
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn confirm_delete_dialog(
    id: impl Into<ElementId>,
    open: bool,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    confirm_label: impl Into<SharedString>,
    busy: bool,
    palette: &ThemePalette,
    scheme: ColorScheme,
    on_cancel: impl Fn(&(), &mut Window, &mut App) + 'static,
    on_confirm: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> AnyElement {
    let cancel_rc = std::rc::Rc::new(on_cancel);
    let dismiss_rc = cancel_rc.clone();
    let confirm_rc = std::rc::Rc::new(on_confirm);
    let description = description.into();
    let content = div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .p(px(24.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_role(TextRole::SmallHeading)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.foreground.rgb()))
                        .child(title.into()),
                )
                .children((!description.is_empty()).then(|| {
                    div()
                        .text_role(TextRole::Secondary)
                        .text_color(rgb(palette.muted_foreground.rgb()))
                        .child(description)
                })),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.))
                .child(
                    mumo_button(
                        "confirm-cancel",
                        ButtonVariant::Ghost,
                        ButtonSize::Default,
                        palette,
                    )
                    .disabled(busy)
                    .text_label(ui_text!("common.cancel"))
                    .on_click(move |_, window, cx| cancel_rc(&(), window, cx)),
                )
                .child(
                    mumo_button(
                        "confirm-danger",
                        ButtonVariant::Destructive,
                        ButtonSize::Default,
                        palette,
                    )
                    .disabled(busy)
                    .text_label(confirm_label)
                    .on_click(move |_, window, cx| confirm_rc(&(), window, cx)),
                ),
        );

    mumo_dialog(id, open, DialogSize::Center, palette, scheme, content)
        .max_width(420.0)
        .on_dismiss(move |_, window, cx| {
            if !busy {
                dismiss_rc(&(), window, cx);
            }
        })
        .into_any_element()
}
