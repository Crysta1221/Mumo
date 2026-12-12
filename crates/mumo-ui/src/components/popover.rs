use std::{cell::RefCell, rc::Rc, time::Instant};

use gpui_kit::{
    Anchor, AnyElement, App, Bounds, Context, ElementId, FocusHandle, Hsla, InteractiveElement,
    IntoElement, ParentElement, Pixels, RenderOnce, StyleRefinement, Styled, Window,
    base::{Popover, PopoverState, Positioner, Selectable, StyledExt},
    deferred, div,
    prelude::FluentBuilder as _,
    px,
};

use crate::{
    motion::{EASE_OUT, EASE_SETTLE, PresenceState, PresenceTiming},
    titlebar::overlay_bounds,
};

type Trigger = Box<dyn FnOnce(bool, &Window, &App) -> AnyElement>;
type Content =
    Box<dyn FnOnce(&mut PopoverState, &mut Window, &mut Context<PopoverState>) -> AnyElement>;
type OpenChange = Box<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct MumoPopover {
    id: ElementId,
    anchor: Anchor,
    offset: Pixels,
    trigger: Option<Trigger>,
    content: Option<Content>,
    focus: Option<FocusHandle>,
    on_open_change: Option<OpenChange>,
    style: StyleRefinement,
}

impl MumoPopover {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            anchor: Anchor::TopLeft,
            offset: px(0.),
            trigger: None,
            content: None,
            focus: None,
            on_open_change: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    pub fn offset(mut self, offset: Pixels) -> Self {
        self.offset = offset;
        self
    }

    pub fn trigger(self, trigger: impl Selectable + IntoElement + 'static) -> Self {
        self.trigger_with(move |open, _, _| {
            let already_open = trigger.is_open();
            trigger.open(open || already_open).into_any_element()
        })
    }

    pub fn trigger_with(
        mut self,
        build: impl FnOnce(bool, &Window, &App) -> AnyElement + 'static,
    ) -> Self {
        self.trigger = Some(Box::new(build));
        self
    }

    pub fn content<E: IntoElement>(
        mut self,
        build: impl FnOnce(&mut PopoverState, &mut Window, &mut Context<PopoverState>) -> E + 'static,
    ) -> Self {
        self.content = Some(Box::new(move |state, window, cx| {
            build(state, window, cx).into_any_element()
        }));
        self
    }

    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn on_open_change(
        mut self,
        handle: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Box::new(handle));
        self
    }
}

impl Styled for MumoPopover {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

struct Visual {
    presence: PresenceState,
    bounds: Option<Bounds<Pixels>>,
    sample: (f32, bool),
}

impl RenderOnce for MumoPopover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let visual = window
            .use_keyed_state(super::keyed_id("popover-visual", &self.id), cx, |_, _| {
                Rc::new(RefCell::new(Visual {
                    presence: PresenceState::new(false),
                    bounds: None,
                    sample: (0., false),
                }))
            })
            .read(cx)
            .clone();
        let builder = Rc::new(RefCell::new(self.content));
        let exit_builder = builder.clone();
        let positions = visual.clone();
        let entrance = visual.clone();
        let anchor = self.anchor;
        let id = self.id.clone();
        // Deferred painting does not restore the trigger's inherited text style.
        let foreground = window.text_style().color;
        Popover::new(self.id)
            .refine_style(&self.style)
            .anchor(anchor)
            .offset(self.offset)
            .boundary(overlay_bounds(window))
            .when_some(self.focus, |popover, focus| popover.track_focus(&focus))
            .when_some(self.on_open_change, |popover, handle| {
                popover.on_open_change(handle)
            })
            .on_position(move |position, _| positions.borrow_mut().bounds = Some(position.bounds))
            .trigger_with(move |open, window, cx| {
                let trigger = self
                    .trigger
                    .map_or_else(|| div().into_any_element(), |build| build(open, window, cx));
                let mut visual = visual.borrow_mut();
                visual.sample = visual.presence.sample_open(
                    open,
                    Instant::now(),
                    (
                        PresenceTiming::new(180, EASE_SETTLE),
                        PresenceTiming::new(130, EASE_OUT),
                    ),
                    cx.reduce_motion(),
                );
                if !open
                    && visual.sample.0 > 0.
                    && let Some(bounds) = visual.bounds
                    && let Some(build) = exit_builder.borrow_mut().take()
                {
                    return div()
                        .child(trigger)
                        .child(deferred(PopoverExit {
                            id,
                            bounds,
                            anchor,
                            build,
                            sample: visual.sample,
                            foreground,
                        }))
                        .into_any_element();
                }
                trigger
            })
            .content(move |state, window, cx| {
                let (opacity, moving) = entrance.borrow().sample;
                if moving {
                    window.request_animation_frame();
                }
                let body = builder
                    .borrow_mut()
                    .take()
                    .map(|build| build(state, window, cx));
                popup_motion(anchor, opacity, foreground).children(body)
            })
    }
}

// The native popover closes immediately for input and focus. Keep its final
// surface at the measured position for the exit animation.
#[derive(IntoElement)]
struct PopoverExit {
    id: ElementId,
    bounds: Bounds<Pixels>,
    anchor: Anchor,
    build: Content,
    sample: (f32, bool),
    foreground: Hsla,
}

impl RenderOnce for PopoverExit {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (opacity, moving) = self.sample;
        if moving {
            window.request_animation_frame();
        }
        let preview =
            window.use_keyed_state(super::keyed_id("popover-exit", &self.id), cx, |_, cx| {
                PopoverState::new(false, cx)
            });
        let content = preview.update(cx, |state, cx| (self.build)(state, window, cx));
        Positioner::corner(Anchor::TopLeft, self.bounds.origin)
            .boundary(overlay_bounds(window))
            .child(
                popup_motion(self.anchor, opacity, self.foreground)
                    .child(content)
                    // Child controls must stop receiving input when the popover closes.
                    .child(
                        div()
                            .id("closed-popover-surface")
                            .absolute()
                            .inset_0()
                            .occlude(),
                    ),
            )
    }
}

fn popup_motion(anchor: Anchor, opacity: f32, foreground: Hsla) -> gpui_kit::Div {
    let (x, y) = match anchor {
        Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight => (0.0, 4.0),
        Anchor::LeftCenter => (-4.0, 0.0),
        Anchor::RightCenter => (4.0, 0.0),
        _ => (0.0, -4.0),
    };
    div()
        .relative()
        .top(px(y * (1.0 - opacity)))
        .left(px(x * (1.0 - opacity)))
        .text_color(foreground)
        .opacity(opacity)
}
