use gpui_kit::{
    App, Bounds, Element, ElementId, GlobalElementId, HitboxBehavior, InspectorElementId, LayoutId,
    Pixels, Point, SharedString, Subscription, TextLayout, Window,
    base::{TextSelectionHandle, TextSelectionRegistration, TextSelectionRun, Theme},
    fill, point,
};

/// The standard SelectableText cannot accept an already styled layout (e.g. mixed
/// font families or an InteractiveText link). Register that same layout instead.
pub(super) struct SelectableStyled<E> {
    id: ElementId,
    text: SharedString,
    layout: TextLayout,
    order: u64,
    inner: E,
}

struct Selection {
    handle: TextSelectionHandle,
    _refresh: Subscription,
}

impl<E> SelectableStyled<E> {
    pub(super) fn new(
        id: impl Into<ElementId>,
        text: SharedString,
        layout: TextLayout,
        order: u64,
        inner: E,
    ) -> Self {
        Self {
            id: id.into(),
            text,
            layout,
            order,
            inner,
        }
    }
}

impl<E: Element> Element for SelectableStyled<E> {
    type RequestLayoutState = (E::RequestLayoutState, TextSelectionHandle);
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let handle = window.with_element_state(
            id.expect("selectable Markdown needs an element id"),
            |state: Option<Selection>, window| {
                let state = state.unwrap_or_else(|| {
                    let handle = TextSelectionHandle::new("", cx);
                    let refresh = handle.refresh_window_on_change(window, cx);
                    Selection {
                        handle,
                        _refresh: refresh,
                    }
                });
                (state.handle.clone(), state)
            },
        );
        let (layout_id, inner) = self.inner.request_layout(id, inspector, window, cx);
        (layout_id, (inner, handle))
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (inner, handle): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let state = self
            .inner
            .prepaint(id, inspector, bounds, inner, window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        handle.register(
            TextSelectionRegistration::new(hitbox, bounds)
                .with_document_order(self.order)
                .with_text_bounds(vec![bounds])
                .with_rendered_element(handle, window, cx),
            window,
            cx,
        );
        state
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (inner, handle): &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let run = TextSelectionRun::new(self.text.clone(), self.layout.clone(), bounds)
            .with_document_order(self.order);
        let projection = handle.update_runs(&[run], cx);
        let color = Theme::global(cx).tokens.colors.selection;
        for range in projection.ranges().iter().flatten() {
            if let (Some(start), Some(end)) = (
                self.layout.position_for_index(range.start),
                self.layout.position_for_index(range.end),
            ) {
                for quad in
                    selection_quads(start, end, self.layout.bounds(), self.layout.line_height())
                        .into_iter()
                        .flatten()
                {
                    window.paint_quad(fill(quad, color));
                }
            }
        }
        self.inner
            .paint(id, inspector, bounds, inner, prepaint, window, cx);
    }
}

fn selection_quads(
    start: Point<Pixels>,
    end: Point<Pixels>,
    bounds: Bounds<Pixels>,
    line: Pixels,
) -> [Option<Bounds<Pixels>>; 3] {
    fn quad(a: Point<Pixels>, b: Point<Pixels>) -> Option<Bounds<Pixels>> {
        (a.x < b.x && a.y < b.y).then(|| Bounds::from_corners(a, b))
    }
    if start.y == end.y {
        return [quad(start, point(end.x, end.y + line)), None, None];
    }
    [
        quad(start, point(bounds.right(), start.y + line)),
        quad(
            point(bounds.left(), start.y + line),
            point(bounds.right(), end.y),
        ),
        quad(point(bounds.left(), end.y), point(end.x, end.y + line)),
    ]
}

#[cfg(test)]
#[test]
fn wrapped_selection_paints_first_full_middle_and_last_lines() {
    use gpui_kit::px;
    let bounds = Bounds::from_corners(point(px(10.), px(20.)), point(px(210.), px(100.)));
    let actual = selection_quads(
        point(px(75.), px(20.)),
        point(px(60.), px(60.)),
        bounds,
        px(20.),
    );
    assert_eq!(
        actual.map(|quad| quad.map(|b| (b.left(), b.top(), b.right(), b.bottom()))),
        [
            Some((px(75.), px(20.), px(210.), px(40.))),
            Some((px(10.), px(40.), px(210.), px(60.))),
            Some((px(10.), px(60.), px(60.), px(80.))),
        ]
    );
}
