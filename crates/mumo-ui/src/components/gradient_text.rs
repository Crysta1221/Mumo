use std::time::{Duration, Instant};

use gpui_kit::{
    App, ElementId, FontWeight, HighlightStyle, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, Styled, StyledText, Window, div, px,
};
use mumo_core::theme::ThemePalette;

use crate::motion::mix_color_oklch;

const SHIMMER_PERIOD_MS: f32 = 1800.0;

struct GradientState {
    started_at: Instant,
}

/// Shimmering status label (`1800ms` wave sweep across characters) matching `backup/src/components/ui/gradient-text.tsx`.
#[derive(IntoElement)]
pub struct GradientText {
    id: ElementId,
    text: String,
    palette: ThemePalette,
    size_px: f32,
}

pub fn gradient_text(
    id: impl Into<ElementId>,
    text: impl Into<String>,
    palette: &ThemePalette,
) -> GradientText {
    GradientText {
        id: id.into(),
        text: text.into(),
        palette: *palette,
        size_px: 14.0,
    }
}

impl GradientText {
    pub fn size(mut self, size_px: f32) -> Self {
        self.size_px = size_px;
        self
    }
}

impl RenderOnce for GradientText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        let state = window.use_keyed_state(
            crate::components::keyed_id("mumo-gradient-text", &self.id),
            cx,
            |_, _| GradientState { started_at: now },
        );
        let phase = if reduce_motion || self.text.is_empty() {
            0.5
        } else {
            window.request_animation_frame();
            let elapsed_ms = now
                .saturating_duration_since(state.read(cx).started_at)
                .as_secs_f32()
                * 1000.0;
            (elapsed_ms % SHIMMER_PERIOD_MS) / SHIMMER_PERIOD_MS
        };

        let char_count = self.text.chars().count().max(1);
        let center = -0.35 + phase * 1.7;
        let mut styles = Vec::with_capacity(char_count);
        for (i, (byte_start, ch)) in self.text.char_indices().enumerate() {
            let norm = (i as f32 + 0.5) / char_count as f32;
            let dist = (norm - center).abs();
            let highlight = (1.0 - dist / 0.35).clamp(0.0, 1.0);
            let smooth = highlight * highlight * (3.0 - 2.0 * highlight);
            let color = mix_color_oklch(self.palette.muted_foreground, self.palette.foreground, smooth);
            styles.push((
                byte_start..byte_start + ch.len_utf8(),
                HighlightStyle {
                    color: Some(gpui_kit::rgb(color.rgb()).into()),
                    ..HighlightStyle::default()
                },
            ));
        }

        div()
            .id(self.id)
            .text_size(px(self.size_px))
            .font_weight(FontWeight::NORMAL)
            .child(StyledText::new(SharedString::from(self.text)).with_highlights(styles))
    }
}

#[allow(dead_code)]
const _PERIOD_CHECK: Duration = Duration::from_millis(1800);
