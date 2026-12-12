use std::time::Instant;

use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    ScrollHandle, Styled, Window, canvas, div, px,
};

use crate::motion::{EASE_SETTLE, PresenceState, PresenceTiming};

const REVEAL_MOTION: PresenceTiming = PresenceTiming::new(250, EASE_SETTLE);

struct RevealState {
    presence: PresenceState,
    measured_height: Option<f32>,
    open: bool,
    scroll_when_settled: bool,
}

type RevealContent = Box<dyn FnOnce(&mut Window, &mut App) -> AnyElement>;

/// Smooth `250ms EASE_SETTLE` vertical height + opacity collapse matching `backup/src/components/reveal.tsx`.
#[derive(IntoElement)]
pub struct Reveal {
    id: ElementId,
    open: bool,
    child: RevealContent,
    timing: PresenceTiming,
    scroll: Option<ScrollHandle>,
}

pub fn reveal(id: impl Into<ElementId>, open: bool, child: impl IntoElement) -> Reveal {
    let child = child.into_any_element();
    reveal_lazy(id, open, |_, _| child)
}

pub(crate) fn reveal_lazy(
    id: impl Into<ElementId>,
    open: bool,
    child: impl FnOnce(&mut Window, &mut App) -> AnyElement + 'static,
) -> Reveal {
    Reveal {
        id: id.into(),
        open,
        child: Box::new(child),
        timing: REVEAL_MOTION,
        scroll: None,
    }
}

impl Reveal {
    pub fn timing(mut self, timing: PresenceTiming) -> Self {
        self.timing = timing;
        self
    }

    /// Keep the last section in view once its opening layout has reached its full height.
    pub fn scroll_to_bottom_on_open(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }
}

impl RenderOnce for Reveal {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        let state = window.use_keyed_state(
            crate::components::keyed_id("mumo-reveal", &self.id),
            cx,
            |_, _| RevealState {
                presence: PresenceState::new(self.open),
                measured_height: None,
                open: self.open,
                scroll_when_settled: false,
            },
        );

        let (mounted, fraction, running, measured_height) = state.update(cx, |s, _| {
            if s.open != self.open {
                s.open = self.open;
                s.scroll_when_settled = self.open;
            }
            let (fraction, running) =
                s.presence
                    .sample_open(self.open, now, (self.timing, self.timing), reduce_motion);
            if !running
                && std::mem::take(&mut s.scroll_when_settled)
                && let Some(scroll) = &self.scroll
            {
                scroll.scroll_to_bottom();
            }
            let mounted = s.presence.is_mounted();
            (mounted, fraction, running, s.measured_height)
        });

        if !mounted {
            return div().into_any_element();
        }
        if running && !reduce_motion {
            window.request_animation_frame();
        }

        let measure_state = state.clone();
        let settled_open = !running && self.open;
        let inner = div()
            .flex_shrink_0()
            .w_full()
            .relative()
            .child((self.child)(window, cx))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let h = f32::from(bounds.size.height);
                        if h > 0.0 {
                            let first_measure = measure_state.update(cx, |s, _| {
                                let was_none = s.measured_height.is_none();
                                s.measured_height = Some(h);
                                was_none
                            });
                            if first_measure {
                                window.request_animation_frame();
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );

        if settled_open {
            return div().id(self.id).w_full().child(inner).into_any_element();
        }

        match measured_height {
            Some(total_h) => div()
                .id(self.id)
                .w_full()
                .overflow_hidden()
                .h(px(total_h * fraction.clamp(0.0, 1.0)))
                .opacity(fraction.clamp(0.0, 1.0))
                .child(inner)
                .into_any_element(),
            None => div()
                .id(self.id)
                .relative()
                .w_full()
                .h(px(0.))
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .opacity(0.0)
                        .child(inner),
                )
                .into_any_element(),
        }
    }
}
