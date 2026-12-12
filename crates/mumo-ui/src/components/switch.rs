use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
    base::Switch, div, px, rgb,
};
use mumo_core::theme::{Color, ColorScheme, Oklch, ThemePalette};

use crate::motion::{EASE_SETTLE, Transition, mix, mix_color_oklch, rgba_alpha};

const SWITCH_DURATION: Duration = Duration::from_millis(200);
const TRACK_WIDTH: f32 = 36.0;
const TRACK_HEIGHT: f32 = 20.0;
const THUMB_SIZE: f32 = 16.0;

type ToggleHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

struct SwitchAnimState {
    progress: Transition<1>,
}

/// Animated Mumo pill switch (`36x20px` track, `16px` thumb with 200ms `EASE_SETTLE` slide).
#[derive(IntoElement)]
pub struct MumoSwitch {
    id: ElementId,
    checked: bool,
    disabled: bool,
    palette: ThemePalette,
    scheme: ColorScheme,
    accessibility_label: Option<SharedString>,
    on_toggle: Option<ToggleHandler>,
}

pub fn mumo_switch(
    id: impl Into<ElementId>,
    checked: bool,
    palette: &ThemePalette,
    scheme: ColorScheme,
) -> MumoSwitch {
    MumoSwitch {
        id: id.into(),
        checked,
        disabled: false,
        palette: *palette,
        scheme,
        accessibility_label: None,
        on_toggle: None,
    }
}

impl MumoSwitch {
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn on_toggle(
        mut self,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }

    pub fn on_change(
        self,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle(handler)
    }
}

impl RenderOnce for MumoSwitch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let target = if self.checked { 1.0 } else { 0.0 };
        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        let state = window.use_keyed_state(
            crate::components::keyed_id("mumo-switch", &self.id),
            cx,
            |_, _| SwitchAnimState {
                progress: Transition::new([target]),
            },
        );
        let (factor, running) = state.update(cx, |anim, _| {
            if reduce_motion {
                anim.progress = Transition::new([target]);
                (target, false)
            } else {
                anim.progress
                    .retarget([target], now, SWITCH_DURATION, EASE_SETTLE);
                let (vals, running) = anim.progress.sample(now, SWITCH_DURATION, EASE_SETTLE);
                (vals[0].clamp(0.0, 1.0), running)
            }
        });
        if running && !reduce_motion {
            window.request_animation_frame();
        }

        // Derive the unchecked track from neutral surface + foreground rather than `palette.input`,
        // because imported VS Code themes frequently map `input.border` to an accent color that
        // makes an OFF switch look ON.
        let unchecked_raw = mix_color_oklch(
            self.palette.card,
            self.palette.foreground,
            if self.scheme.is_dark() { 0.20 } else { 0.22 },
        );
        let unchecked_lch = Oklch::from_color(unchecked_raw);
        let unchecked_bg = Oklch {
            c: unchecked_lch.c.min(0.025),
            ..unchecked_lch
        }
        .to_color();
        let track_color = mix_color_oklch(unchecked_bg, self.palette.primary, factor);
        let thumb_unchecked = if self.scheme.is_dark() {
            self.palette.foreground
        } else {
            Color::WHITE
        };
        let thumb_color = mix_color_oklch(thumb_unchecked, self.palette.primary_foreground, factor);
        let thumb_x = mix(2.0, 18.0, factor);

        let mut control = Switch::new(self.id)
            .checked(self.checked)
            .disabled(self.disabled)
            .relative()
            .flex()
            .items_center()
            .flex_shrink_0()
            .w(px(TRACK_WIDTH))
            .h(px(TRACK_HEIGHT))
            .rounded_full()
            .bg(if self.disabled {
                rgba_alpha(track_color, 0.5)
            } else {
                rgb(track_color.rgb()).into()
            });

        if let Some(label) = self.accessibility_label {
            control = control.accessibility_label(label);
        }
        if let Some(on_toggle) = self.on_toggle {
            control = control.on_change(move |next, _, window, cx| {
                on_toggle(&next, window, cx);
            });
        }

        control.child(
            div()
                .absolute()
                .top(px(2.0))
                .left(px(thumb_x))
                .w(px(THUMB_SIZE))
                .h(px(THUMB_SIZE))
                .rounded_full()
                .bg(rgb(thumb_color.rgb()))
                .shadow_xs(),
        )
    }
}
