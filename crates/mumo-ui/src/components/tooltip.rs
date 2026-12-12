use std::{cell::Cell, collections::HashMap, rc::Rc, time::Instant};

use gpui_kit::{
    AnyElement, AnyWindowHandle, App, BorrowAppContext as _, Bounds, DispatchPhase, Div, Element,
    ElementId, Entity, FontWeight, Global, GlobalElementId, HitboxBehavior, InspectorElementId,
    IntoElement, LayoutId, MouseDownEvent, MouseExitEvent, MouseMoveEvent, ParentElement, Pixels,
    Point, Render, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Subscription,
    WeakEntity, Window,
    base::{Placement, Positioner, Tooltip as BaseTooltip},
    canvas, deferred, div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::theme::{Oklch, ThemePalette};

use crate::{
    motion::{EASE_OUT, EASE_SETTLE, PresenceState, PresenceTiming, mix, rgba_alpha},
    theme,
    titlebar::overlay_bounds,
};

/// Render keyboard shortcut keycaps (`Ctrl + 1`, etc.) matching `backup/src/components/shortcut.tsx`.
pub fn shortcut_badge(keys: &[&'static str], on_dark_tooltip: bool, palette: &ThemePalette) -> Div {
    keycaps(keys.iter().copied(), on_dark_tooltip, palette)
}

/// Render shortcut keycaps from a configured shortcut.
pub fn keycaps<'a>(
    keys: impl IntoIterator<Item = &'a str>,
    on_dark_tooltip: bool,
    palette: &ThemePalette,
) -> Div {
    let dark_theme = Oklch::from_color(palette.background).l < 0.5;
    let (bg, text) = if on_dark_tooltip {
        let cap_alpha = if dark_theme { 0.10 } else { 0.20 };
        (
            rgba_alpha(palette.background, cap_alpha),
            rgba_alpha(palette.background, 0.70),
        )
    } else {
        (
            rgb(palette.muted.rgb()).into(),
            rgb(palette.muted_foreground.rgb()).into(),
        )
    };

    let mut row = div().flex().items_center().gap(px(4.));
    for (index, key) in keys.into_iter().enumerate() {
        if index > 0 {
            row = row.child(
                div()
                    .relative()
                    .top(px(-0.75))
                    .text_size(px(12.))
                    .text_color(text)
                    .child("+"),
            );
        }
        let cap = div()
            .flex()
            .items_center()
            .justify_center()
            .bg(bg)
            .text_color(text)
            .font_weight(FontWeight::MEDIUM)
            .h(px(20.))
            .min_w(px(20.))
            .px(px(4.))
            .rounded(px(6.))
            .when(on_dark_tooltip, |cap| cap.rounded_full())
            .text_size(px(12.))
            .line_height(px(16.))
            .child(SharedString::from(key.to_owned()));
        row = row.child(cap);
    }
    row
}

struct MumoTooltipView {
    id: ElementId,
    label: SharedString,
    keys: &'static [&'static str],
    fallback_palette: ThemePalette,
    placement: Placement,
    trigger: Rc<Cell<Option<Bounds<Pixels>>>>,
    popup: Rc<Cell<Option<Bounds<Pixels>>>>,
    presence: PresenceState,
    open: bool,
    pressed: bool,
    keyboard_focus: bool,
}

struct TooltipGroup {
    active: HashMap<AnyWindowHandle, WeakEntity<MumoTooltipView>>,
    _escape: Subscription,
}

impl Global for TooltipGroup {}

pub(crate) fn init(cx: &mut App) {
    let escape = cx.observe_keystrokes(|event, window, cx| {
        if event.keystroke.key == "escape"
            && let Some(active) = cx
                .global::<TooltipGroup>()
                .active
                .get(&window.window_handle())
                .and_then(WeakEntity::upgrade)
        {
            active.update(cx, |tooltip, cx| {
                tooltip.pressed = true;
                tooltip.open = false;
                cx.notify();
            });
        }
    });
    cx.set_global(TooltipGroup {
        active: HashMap::new(),
        _escape: escape,
    });
}

fn show_tooltip(view: &Entity<MumoTooltipView>, window: &Window, cx: &mut App) {
    let mut instant = false;
    if cx.has_global::<TooltipGroup>() {
        let previous = cx
            .update_global::<TooltipGroup, _>(|group, _| {
                group
                    .active
                    .insert(window.window_handle(), view.downgrade())
            })
            .and_then(|previous| previous.upgrade());
        if let Some(previous) = previous.filter(|previous| previous != view) {
            instant = previous.update(cx, |tooltip, cx| {
                let visible = tooltip.presence.is_mounted() || tooltip.open;
                tooltip.open = false;
                tooltip.presence = PresenceState::new(false);
                cx.notify();
                visible
            });
        }
    }
    view.update(cx, |tooltip, cx| {
        tooltip.open = true;
        if instant {
            tooltip.presence = PresenceState::new(true);
        }
        cx.notify();
    });
}

fn in_hover_gap(trigger: Bounds<Pixels>, popup: Bounds<Pixels>, position: Point<Pixels>) -> bool {
    let (left, right) = if trigger.left() <= popup.left() {
        (trigger, popup)
    } else {
        (popup, trigger)
    };
    let (top, bottom) = if trigger.top() <= popup.top() {
        (trigger, popup)
    } else {
        (popup, trigger)
    };
    ((top.bottom()..=bottom.top()).contains(&position.y)
        && (top.left().min(bottom.left())..=top.right().max(bottom.right())).contains(&position.x))
        || ((left.right()..=right.left()).contains(&position.x)
            && (left.top().min(right.top())..=left.bottom().max(right.bottom()))
                .contains(&position.y))
}

impl Render for MumoTooltipView {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let palette = theme(cx).unwrap_or(self.fallback_palette);
        let has_keys = !self.keys.is_empty();
        let reduced = cx.reduce_motion();
        let (progress, moving) = self.presence.sample_open(
            self.open && window.is_window_active(),
            Instant::now(),
            (
                PresenceTiming::new(if reduced { 100 } else { 140 }, EASE_SETTLE),
                PresenceTiming::new(100, EASE_OUT),
            ),
            false,
        );
        if moving {
            window.request_animation_frame();
        }
        let Some(trigger) = self.trigger.get().filter(|_| self.presence.is_mounted()) else {
            self.popup.set(None);
            return div().into_any_element();
        };
        let motion = if reduced { 1. } else { progress };
        let scale = mix(0.97, 1.0, motion);
        let body = BaseTooltip::new(self.id.clone())
            .opacity(progress)
            .flex()
            .items_center()
            .gap(px(6. * scale))
            .max_w(px(320.))
            .rounded(px(16. * scale))
            .bg(rgb(palette.foreground.rgb()))
            .text_color(rgb(palette.background.rgb()))
            .pl(px(12. * scale))
            .pr(px(if has_keys { 6. } else { 12. } * scale))
            .py(px(6. * scale))
            .text_size(px(12. * scale))
            .line_height(px(16. * scale))
            .font_weight(FontWeight::NORMAL)
            .child(self.label.clone())
            .when(has_keys, |box_el| {
                box_el.child(shortcut_badge(self.keys, true, &palette))
            });
        let popup = self.popup.clone();
        deferred(
            Positioner::side(trigger)
                .placement(self.placement)
                .offset(px(mix(2., 4., motion)))
                .margin(px(4.))
                .boundary(overlay_bounds(window))
                .on_position(move |position| popup.set(Some(position.bounds)))
                .when(self.open, |positioner| positioner.occlude())
                .child(body),
        )
        .with_priority(200)
        .into_any_element()
    }
}

/// Attach a `base-maia` text tooltip to any `StatefulInteractiveElement`.
pub fn with_tooltip<E: StatefulInteractiveElement + ParentElement + IntoElement + 'static>(
    element: E,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    palette: &ThemePalette,
) -> impl IntoElement {
    with_tooltip_shortcut(element, id, label, &[], palette)
}

/// Attach a `base-maia` tooltip with shortcut keycaps (`Ctrl + K`, etc.).
pub fn with_tooltip_shortcut<
    E: StatefulInteractiveElement + ParentElement + IntoElement + 'static,
>(
    element: E,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    keys: &'static [&'static str],
    palette: &ThemePalette,
) -> impl IntoElement {
    with_tooltip_shortcut_on_side(element, id, label, keys, Placement::Top, palette)
}

pub(crate) fn with_tooltip_shortcut_on_side<
    E: StatefulInteractiveElement + ParentElement + IntoElement + 'static,
>(
    element: E,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    keys: &'static [&'static str],
    placement: Placement,
    palette: &ThemePalette,
) -> impl IntoElement {
    TooltipTrigger {
        element,
        id: id.into(),
        label: label.into(),
        keys,
        fallback_palette: *palette,
        placement,
    }
}

#[derive(IntoElement)]
struct TooltipTrigger<E: StatefulInteractiveElement + ParentElement + IntoElement + 'static> {
    element: E,
    id: ElementId,
    label: SharedString,
    keys: &'static [&'static str],
    fallback_palette: ThemePalette,
    placement: Placement,
}

impl<E: StatefulInteractiveElement + ParentElement + IntoElement + 'static> RenderOnce
    for TooltipTrigger<E>
{
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let view =
            window.use_keyed_state(super::keyed_id("tooltip-trigger", &self.id), cx, |_, _| {
                MumoTooltipView {
                    id: self.id.clone(),
                    label: self.label.clone(),
                    keys: self.keys,
                    fallback_palette: self.fallback_palette,
                    placement: self.placement,
                    trigger: Rc::new(Cell::new(None)),
                    popup: Rc::new(Cell::new(None)),
                    presence: PresenceState::new(false),
                    open: false,
                    pressed: false,
                    keyboard_focus: false,
                }
            });
        view.update(cx, |tooltip, cx| {
            if tooltip.label != self.label
                || tooltip.keys != self.keys
                || tooltip.fallback_palette != self.fallback_palette
            {
                tooltip.label = self.label;
                tooltip.keys = self.keys;
                tooltip.fallback_palette = self.fallback_palette;
                cx.notify();
            }
        });
        let measure = view.clone();
        let input = view.clone();
        let focus = view.downgrade();
        let child = self
            .element
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let tooltip = measure.read(cx);
                        if tooltip.trigger.replace(Some(bounds)) != Some(bounds) && tooltip.open {
                            let id = measure.entity_id();
                            window.on_next_frame(move |_, cx| cx.notify(id));
                        }
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |_, hitbox, window, _| {
                        let hitbox = Rc::new(hitbox);
                        let trigger = hitbox.clone();
                        let view = input.clone();
                        let exit = input.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble {
                                return;
                            }
                            let hovered = hitbox.is_hovered(window);
                            let tooltip = input.read(cx);
                            let over_popup = tooltip.open
                                && tooltip.popup.get().is_some_and(|popup| {
                                    popup.contains(&event.position)
                                        || tooltip.trigger.get().is_some_and(|bounds| {
                                            in_hover_gap(bounds, popup, event.position)
                                        })
                                });
                            let show = window.is_window_active()
                                && event.pressed_button.is_none()
                                && (((hovered || tooltip.keyboard_focus) && !tooltip.pressed)
                                    || over_popup);
                            if show && !tooltip.open {
                                show_tooltip(&input, window, cx);
                            } else if !show && (tooltip.open || (!hovered && tooltip.pressed)) {
                                input.update(cx, |tooltip, cx| {
                                    tooltip.open = false;
                                    tooltip.pressed &= hovered || tooltip.keyboard_focus;
                                    cx.notify();
                                });
                            }
                        });
                        window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture
                                && (trigger.is_hovered(window) || view.read(cx).open)
                            {
                                view.update(cx, |tooltip, cx| {
                                    tooltip.open = false;
                                    tooltip.pressed = trigger.is_hovered(window);
                                    cx.notify();
                                });
                            }
                        });
                        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture && !exit.read(cx).keyboard_focus {
                                exit.update(cx, |tooltip, cx| {
                                    if tooltip.open || tooltip.pressed {
                                        tooltip.open = false;
                                        tooltip.pressed = false;
                                        cx.notify();
                                    }
                                });
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(div().absolute().inset_0().child(view))
            .into_any_element();
        TooltipFocusScope { child, focus }
    }
}

// Observe keyboard focus assigned by the trigger without changing its tab order or layout.
struct TooltipFocusScope {
    child: AnyElement,
    focus: WeakEntity<MumoTooltipView>,
}

impl Element for TooltipFocusScope {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let focused = self.child.prepaint(window, cx).is_some() && window.last_input_was_keyboard();
        if let Some(view) = self.focus.upgrade()
            && focused != view.read(cx).keyboard_focus
        {
            let view = view.downgrade();
            window.on_next_frame(move |window, cx| {
                let Some(view) = view.upgrade() else { return };
                view.update(cx, |tooltip, cx| {
                    tooltip.keyboard_focus = focused;
                    tooltip.pressed = false;
                    if !focused
                        && !tooltip
                            .trigger
                            .get()
                            .is_some_and(|bounds| bounds.contains(&window.mouse_position()))
                    {
                        tooltip.open = false;
                    }
                    cx.notify();
                });
                if focused {
                    show_tooltip(&view, window, cx);
                }
            });
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, size};

    #[test]
    fn accepts_movement_across_the_gap_beside_or_above_a_trigger() {
        let trigger = Bounds::new(point(px(40.), px(60.)), size(px(20.), px(20.)));
        let above = Bounds::new(point(px(25.), px(36.)), size(px(50.), px(20.)));
        let right = Bounds::new(point(px(64.), px(60.)), size(px(50.), px(20.)));
        assert!(in_hover_gap(trigger, above, point(px(50.), px(58.))));
        assert!(in_hover_gap(trigger, right, point(px(62.), px(70.))));
        assert!(!in_hover_gap(trigger, above, point(px(86.), px(58.))));
    }
}
