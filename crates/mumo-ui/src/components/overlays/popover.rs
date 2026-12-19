use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

use gpui_kit::{
    Anchor, AnyElement, App, Bounds, Context, Element, ElementId, FocusHandle, GlobalElementId,
    Hsla, InspectorElementId, InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels,
    RenderOnce, StatefulInteractiveElement, StyleRefinement, Styled, Window,
    base::{ElementExt as _, Popover, PopoverState, Positioner, Selectable, StyledExt},
    deferred, div,
    prelude::FluentBuilder as _,
    px,
};

use crate::{
    motion::{EASE_OUT, EASE_SETTLE, PresenceState, PresenceTiming},
    window::titlebar::overlay_bounds,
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
    preferred_height: Option<Pixels>,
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
            preferred_height: None,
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

    pub fn fit_height(mut self, height: Pixels) -> Self {
        self.preferred_height = Some(height);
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

// RenderOnce children resolve placement during layout, before deferred painting.
thread_local! {
    static PANEL: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
}

pub(in crate::components) fn popover_bounds(window: &Window) -> Bounds<Pixels> {
    let viewport = overlay_bounds(window);
    PANEL
        .get()
        .map_or(viewport, |panel| panel.intersect(&viewport).inset(px(8.)))
}

pub(super) fn settings_scope(child: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
    let bounds = window
        .use_keyed_state("settings-panel-bounds", cx, |_, _| Rc::new(Cell::new(None)))
        .read(cx)
        .clone();
    SettingsScope { child, bounds }.into_any_element()
}

struct SettingsScope {
    child: AnyElement,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Element for SettingsScope {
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
        let previous = PANEL.replace(self.bounds.get());
        let layout = self.child.request_layout(window, cx);
        PANEL.set(previous);
        (layout, ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.bounds.replace(Some(bounds)) != Some(bounds) {
            window.request_animation_frame();
        }
        self.child.prepaint(window, cx);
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

struct Visual {
    presence: PresenceState,
    trigger: Option<Bounds<Pixels>>,
    bounds: Option<Bounds<Pixels>>,
    sample: (f32, bool),
}

impl RenderOnce for MumoPopover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let visual = window
            .use_keyed_state(
                crate::components::keyed_id("popover-visual", &self.id),
                cx,
                |_, _| {
                    Rc::new(RefCell::new(Visual {
                        presence: PresenceState::new(false),
                        trigger: None,
                        bounds: None,
                        sample: (0., false),
                    }))
                },
            )
            .read(cx)
            .clone();
        let builder = Rc::new(RefCell::new(self.content));
        let exit_builder = builder.clone();
        let positions = visual.clone();
        let entrance = visual.clone();
        let boundary = popover_bounds(window);
        let fitted = self
            .preferred_height
            .zip(visual.borrow().trigger)
            .map(|(height, trigger)| {
                crate::components::list_popover::fit_list(self.anchor, height, trigger, boundary)
            });
        let anchor = fitted.map_or(self.anchor, |(anchor, _)| anchor);
        let id = self.id.clone();
        // Deferred painting does not restore the trigger's inherited text style.
        let foreground = window.text_style().color;
        Popover::new(self.id)
            .refine_style(&self.style)
            .anchor(anchor)
            .offset(self.offset)
            .boundary(boundary)
            .when_some(self.focus, |popover, focus| popover.track_focus(&focus))
            .when_some(self.on_open_change, |popover, handle| {
                popover.on_open_change(handle)
            })
            .on_position(move |position, _| positions.borrow_mut().bounds = Some(position.bounds))
            .trigger_with(move |open, window, cx| {
                let trigger = self
                    .trigger
                    .map_or_else(|| div().into_any_element(), |build| build(open, window, cx));
                let trigger = if self.preferred_height.is_some() {
                    let measured = visual.clone();
                    div()
                        .child(trigger)
                        .on_prepaint(move |bounds, window, _| {
                            if measured.borrow_mut().trigger.replace(bounds) != Some(bounds) && open
                            {
                                window.request_animation_frame();
                            }
                        })
                        .into_any_element()
                } else {
                    trigger
                };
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
                            boundary,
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
                let surface = popup_motion(anchor, opacity, foreground).children(body);
                if let Some((_, available)) = fitted
                    && self
                        .preferred_height
                        .is_some_and(|height| height > available)
                {
                    return surface
                        .id("popover-scroll")
                        .max_h(available.max(px(0.)))
                        .overflow_y_scroll()
                        .into_any_element();
                }
                surface.into_any_element()
            })
    }
}

// The native popover closes immediately for input and focus. Keep its final
// surface at the measured position for the exit animation.
#[derive(IntoElement)]
struct PopoverExit {
    id: ElementId,
    bounds: Bounds<Pixels>,
    boundary: Bounds<Pixels>,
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
        let preview = window.use_keyed_state(
            crate::components::keyed_id("popover-exit", &self.id),
            cx,
            |_, cx| PopoverState::new(false, cx),
        );
        let content = preview.update(cx, |state, cx| (self.build)(state, window, cx));
        let boundary = self.boundary;
        Positioner::corner(Anchor::TopLeft, self.bounds.origin)
            .boundary(boundary)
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
