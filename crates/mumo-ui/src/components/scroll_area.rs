use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, DispatchPhase, Div, EntityId, HitboxBehavior, IntoElement, ParentElement, Pixels, Point,
    RenderOnce, ScrollDelta, ScrollEvent, ScrollHandle, Stateful, StatefulInteractiveElement,
    Styled, Window, canvas, point, px,
};

use crate::motion::EASE_OUT;

const DURATION: Duration = Duration::from_millis(100);
const INITIAL_WHEEL_FRACTION: f32 = 0.25;

pub(crate) fn scroll_to_smooth_item(handle: &ScrollHandle, index: usize) {
    // The invisible wheel listener is the first layout child of the viewport.
    handle.scroll_to_item(index + 1);
}

pub(crate) trait SmoothScrollExt {
    fn smooth_scroll(self, handle: &ScrollHandle) -> Self;
    fn smooth_scroll_both_axes(self, handle: &ScrollHandle) -> Self;
}

impl SmoothScrollExt for Stateful<Div> {
    fn smooth_scroll(self, handle: &ScrollHandle) -> Self {
        self.track_scroll(handle)
            .child(WheelScroll::vertical(handle))
    }

    fn smooth_scroll_both_axes(self, handle: &ScrollHandle) -> Self {
        self.track_scroll(handle).child(WheelScroll {
            handle: handle.clone(),
            both_axes: true,
        })
    }
}

// Place the handler before the content so descendant scrollers get first use
// of the wheel and the handler gets it before this viewport's native scroll.
#[derive(IntoElement)]
pub(crate) struct WheelScroll {
    handle: ScrollHandle,
    both_axes: bool,
}

impl WheelScroll {
    pub(crate) fn vertical(handle: &ScrollHandle) -> Self {
        Self {
            handle: handle.clone(),
            both_axes: false,
        }
    }
}

#[derive(Default)]
struct WheelState {
    animation: Option<WheelAnimation>,
    frame_pending: bool,
}

struct WheelAnimation {
    from: Point<Pixels>,
    to: Point<Pixels>,
    last_offset: Point<Pixels>,
    start: Instant,
}

impl RenderOnce for WheelScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window
            .use_keyed_state("smooth-wheel", cx, |_, _| {
                Rc::new(RefCell::new(WheelState::default()))
            })
            .read(cx)
            .clone();
        let measured = self.handle.clone();
        canvas(
            move |_, window, _| window.insert_hitbox(measured.bounds(), HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                let view = window.current_view();
                let line_height = window.line_height();
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || !hitbox.should_handle_scroll(window) {
                        return;
                    }
                    let mut wheel = state.borrow_mut();
                    if !matches!(event.delta, ScrollDelta::Lines(_))
                        || event.modifiers.control
                        || cx.reduce_motion()
                    {
                        wheel.animation = None;
                        return;
                    }

                    let current = self.handle.offset();
                    let target = wheel
                        .animation
                        .as_ref()
                        .filter(|animation| animation.last_offset == current)
                        .map_or(current, |animation| animation.to);
                    let delta = event.delta.pixel_delta(line_height);
                    let next =
                        wheel_target(target, delta, self.handle.max_offset(), self.both_axes);
                    if next == target {
                        if next != current {
                            cx.stop_propagation();
                        }
                        return;
                    }

                    // Respond during this input dispatch and ease the rest on subsequent frames.
                    // This also keeps rapid wheel ticks moving when rendering misses a frame.
                    let offset = current + (next - current) * INITIAL_WHEEL_FRACTION;
                    self.handle.set_offset(offset);
                    cx.notify(view);
                    wheel.animation = Some(WheelAnimation {
                        from: offset,
                        to: next,
                        last_offset: offset,
                        start: Instant::now(),
                    });
                    if !wheel.frame_pending {
                        wheel.frame_pending = true;
                        advance(state.clone(), self.handle.clone(), view, window);
                    }
                    cx.stop_propagation();
                });
            },
        )
        .absolute()
        .size(px(0.))
    }
}

fn wheel_target(
    target: Point<Pixels>,
    delta: Point<Pixels>,
    max: Point<Pixels>,
    both_axes: bool,
) -> Point<Pixels> {
    let delta = if both_axes && delta.x.abs() > delta.y.abs() {
        point(delta.x, px(0.))
    } else {
        point(
            px(0.),
            if !both_axes && delta.y == px(0.) {
                delta.x
            } else {
                delta.y
            },
        )
    };
    let next = target + delta;
    point(next.x.clamp(-max.x, px(0.)), next.y.clamp(-max.y, px(0.)))
}

fn advance(state: Rc<RefCell<WheelState>>, handle: ScrollHandle, view: EntityId, window: &Window) {
    window.on_next_frame(move |window, cx| {
        let mut wheel = state.borrow_mut();
        let Some(mut animation) = wheel
            .animation
            .take()
            .filter(|a| handle.offset() == a.last_offset)
        else {
            wheel.frame_pending = false;
            return;
        };
        let elapsed = animation.start.elapsed();
        let moving = elapsed < DURATION && !cx.reduce_motion();
        let offset = if moving {
            let progress = EASE_OUT.sample(elapsed.as_secs_f32() / DURATION.as_secs_f32());
            animation.from + (animation.to - animation.from) * progress
        } else {
            animation.to
        };
        if offset != animation.last_offset {
            handle.set_offset(offset);
            cx.notify(view);
        }
        wheel.frame_pending = moving;
        if moving {
            animation.last_offset = offset;
            wheel.animation = Some(animation);
            drop(wheel);
            advance(state, handle, view, window);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_delta_preserves_the_active_axis_and_stops_at_the_edge() {
        let max = point(px(200.), px(400.));
        let current = point(px(-40.), px(-50.));
        let diagonal = point(px(-180.), px(-60.));
        assert_eq!(
            wheel_target(current, diagonal, max, true),
            point(px(-200.), px(-50.))
        );
        assert_eq!(
            wheel_target(current, diagonal, max, false),
            point(px(-40.), px(-110.))
        );
        assert_eq!(
            wheel_target(current, point(px(0.), px(90.)), max, true),
            point(px(-40.), px(0.))
        );
    }
}
