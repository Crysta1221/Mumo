//! A validation error belongs to one input and expires on its next edit.
use gpui_kit::{
    Context, Div, Entity, EntityId, Focusable as _, Pixels, ScrollHandle, Styled, Subscription,
    Window,
    base::input::{InputEvent, InputState},
    px, rgb,
};
use mumo_core::theme::ThemePalette;

#[derive(Default)]
pub(crate) struct Validation {
    invalid: Option<(EntityId, Subscription)>,
}

impl Validation {
    pub(crate) fn mark<V: 'static>(
        &mut self,
        field: &Entity<InputState>,
        scroll: &ScrollHandle,
        window: &mut Window,
        cx: &mut Context<V>,
        clear: fn(&mut V),
    ) {
        let change = cx.subscribe(field, move |view, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                clear(view);
                cx.notify();
            }
        });
        self.invalid = Some((field.entity_id(), change));
        field.focus_handle(cx).focus(window, cx);
        // Measure after the toast and any newly expanded controls have taken space.
        let field = field.downgrade();
        let scroll = scroll.clone();
        let view = cx.entity_id();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                if let Some(field) = field.upgrade()
                    && field.focus_handle(cx).is_focused(window)
                {
                    let bounds = field.read(cx).input_bounds();
                    reveal(&scroll, bounds.top(), bounds.bottom());
                    cx.notify(view);
                }
            });
        });
    }

    pub(crate) fn is_active(&self) -> bool {
        self.invalid.is_some()
    }

    pub(crate) fn matches(&self, field: &Entity<InputState>) -> bool {
        self.invalid
            .as_ref()
            .is_some_and(|(id, _)| *id == field.entity_id())
    }

    pub(crate) fn decorate(&self, shell: Div, field: &Entity<InputState>, p: &ThemePalette) -> Div {
        if self.matches(field) {
            shell.border_color(rgb(p.destructive.rgb()))
        } else {
            shell
        }
    }
}

fn reveal(scroll: &ScrollHandle, top: Pixels, bottom: Pixels) {
    let viewport = scroll.bounds();
    let mut offset = scroll.offset();
    let delta = reveal_delta(top, bottom, viewport.top(), viewport.bottom());
    if delta != px(0.) {
        offset.y = (offset.y + delta).clamp(px(0.) - scroll.max_offset().y, px(0.));
        scroll.set_offset(offset);
    }
}

fn reveal_delta(top: Pixels, bottom: Pixels, start: Pixels, end: Pixels) -> Pixels {
    // Include the label above the input and the shell below its text bounds.
    let top = top - px(42.);
    let bottom = bottom + px(20.);
    if top < start {
        start - top
    } else if bottom > end {
        end - bottom
    } else {
        px(0.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_moves_only_enough_to_show_the_label_and_input() {
        assert_eq!(reveal_delta(px(70.), px(90.), px(100.), px(400.)), px(72.));
        assert_eq!(reveal_delta(px(200.), px(220.), px(100.), px(400.)), px(0.));
        assert_eq!(
            reveal_delta(px(440.), px(460.), px(100.), px(400.)),
            px(-80.)
        );
    }
}
