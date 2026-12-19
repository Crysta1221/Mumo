use super::*;

impl Workspace {
    pub(super) fn render_sidebar_wide(
        &mut self,
        sidebar: &SidebarLayout,
        has_bg: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        (!sidebar.responsive).then(|| {
            div()
                .h_full()
                .w(px(sidebar.width))
                .flex_shrink_0()
                .overflow_hidden()
                .child(self.sidebar(
                    sidebar.width,
                    false,
                    has_bg,
                    (sidebar.label_opacity, sidebar.history_opacity),
                    window,
                    cx,
                ))
        })
    }

    pub(super) fn render_sidebar_narrow(
        &mut self,
        sidebar: &SidebarLayout,
        has_bg: bool,
        reduce_motion: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        (sidebar.responsive && self.sidebar_sheet.is_mounted()).then(|| {
            let viewport_width = f32::from(window.viewport_size().width);
            let width = if viewport_width >= 640. {
                (viewport_width * 0.75).min(384.)
            } else {
                viewport_width * 0.75
            };
            let offset = if reduce_motion {
                px(0.)
            } else {
                px(-40.0 * (1.0 - sidebar.sheet_open))
            };
            let sheet_active = self.sidebar_sheet_open;
            let contents = div()
                .id("narrow-sidebar-focus")
                .track_focus(&self.sidebar_sheet_focus)
                .size_full()
                .child(self.sidebar(width, true, has_bg, (1.0, 1.0), window, cx));
            let contents = if sheet_active {
                contents
                    .focus_trap("narrow-sidebar-trap", &self.sidebar_sheet_focus)
                    .into_any_element()
            } else {
                contents.into_any_element()
            };
            div()
                .id("narrow-sidebar-scrim")
                .absolute()
                .inset_0()
                .occlude()
                .bg(hsla(
                    0.0,
                    0.0,
                    0.0,
                    (if self.scheme.is_dark() { 0.55 } else { 0.35 }) * sidebar.sheet_scrim,
                ))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_sidebar_sheet(window, cx);
                }))
                .child(
                    div()
                        .id("narrow-sidebar-sheet")
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(offset)
                        .w(px(width))
                        .opacity(sidebar.sheet_open)
                        .shadow_lg()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(contents),
                )
                .when(!sheet_active, |layer| {
                    layer.child(div().absolute().inset_0().occlude())
                })
                .into_any_element()
        })
    }
}
