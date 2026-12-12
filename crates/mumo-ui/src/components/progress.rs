use std::time::{Duration, Instant};

use gpui_kit::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled, Window,
    div, px, rgb,
};
use mumo_core::theme::ThemePalette;

use crate::motion::rgba_alpha;

const INDETERMINATE_PERIOD_MS: f32 = 1600.0;

struct ProgressAnimState {
    started_at: Instant,
}

/// Determinate (`Some(0..=1)`) or indeterminate (`None`, 1.6s sweep) progress bar.
#[derive(IntoElement)]
pub struct MumoProgress {
    id: ElementId,
    value: Option<f32>,
    palette: ThemePalette,
    height_px: f32,
    bar_color: Option<mumo_core::theme::Color>,
}

pub fn mumo_progress(
    id: impl Into<ElementId>,
    value: Option<f32>,
    palette: &ThemePalette,
) -> MumoProgress {
    MumoProgress {
        id: id.into(),
        value,
        palette: *palette,
        height_px: 8.0,
        bar_color: None,
    }
}

impl MumoProgress {
    pub fn height(mut self, height_px: f32) -> Self {
        self.height_px = height_px.max(2.0);
        self
    }

    pub fn bar_color(mut self, color: mumo_core::theme::Color) -> Self {
        self.bar_color = Some(color);
        self
    }
}

impl RenderOnce for MumoProgress {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self.bar_color.unwrap_or(self.palette.primary);
        let track_bg = if self.bar_color.is_some() {
            rgba_alpha(self.palette.foreground, 0.13)
        } else {
            rgba_alpha(color, 0.20)
        };
        let fill_bg = rgb(color.rgb());

        if let Some(fraction) = self.value {
            let pct = (fraction.clamp(0.0, 1.0) * 100.0).round() / 100.0;
            return div()
                .id(self.id)
                .relative()
                .w_full()
                .h(px(self.height_px))
                .rounded_full()
                .overflow_hidden()
                .bg(track_bg)
                .child(
                    div()
                        .h_full()
                        .w(gpui_kit::relative(pct))
                        .rounded_full()
                        .bg(fill_bg),
                )
                .into_any_element();
        }

        let reduce_motion = cx.reduce_motion();
        let now = Instant::now();
        let state = window.use_keyed_state(
            crate::components::keyed_id("mumo-progress", &self.id),
            cx,
            |_, _| ProgressAnimState { started_at: now },
        );
        let phase = if reduce_motion {
            0.35
        } else {
            window.request_animation_frame();
            let elapsed_ms = now
                .saturating_duration_since(state.read(cx).started_at)
                .as_secs_f32()
                * 1000.0;
            (elapsed_ms % INDETERMINATE_PERIOD_MS) / INDETERMINATE_PERIOD_MS
        };
        let bar_frac = 0.25;
        let left_frac = -bar_frac + phase * (1.0 + bar_frac);

        div()
            .id(self.id)
            .relative()
            .w_full()
            .h(px(self.height_px))
            .rounded_full()
            .overflow_hidden()
            .bg(track_bg)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(gpui_kit::relative(left_frac))
                    .w(gpui_kit::relative(bar_frac))
                    .rounded_full()
                    .bg(fill_bg),
            )
            .into_any_element()
    }
}

#[allow(dead_code)]
const _DURATION_CHECK: Duration = Duration::from_millis(1600);
