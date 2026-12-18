use gpui_kit::{
    Bounds, Div, InteractiveElement, ParentElement, Pixels, StatefulInteractiveElement, Styled,
    Window, WindowControlArea, div, point, px, rgb, size,
};
use mumo_core::theme::{Color, ThemePalette};

const HEIGHT: Pixels = px(36.);

pub(crate) fn overlay_bounds(window: &Window) -> Bounds<Pixels> {
    let viewport = window.viewport_size();
    let top = if cfg!(windows) { HEIGHT } else { px(0.) };
    Bounds::new(
        point(px(0.), top),
        size(viewport.width, (viewport.height - top).max(px(0.))),
    )
}

pub fn titlebar(window: &Window, palette: &ThemePalette) -> gpui_kit::Stateful<Div> {
    let foreground = rgb(palette.foreground.rgb());
    let fade = if window.is_window_active() { 1.0 } else { 0.45 };
    div()
        .id("titlebar")
        .flex()
        .flex_shrink_0()
        .w_full()
        .h(HEIGHT)
        .text_color(gpui_kit::Rgba {
            a: fade,
            ..foreground
        })
        .child(
            div()
                .id("caption")
                .window_control_area(WindowControlArea::Drag)
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .pl(px(12.))
                .text_size(px(12.))
                .child("Mumo"),
        )
        .child(caption_button(
            "minimize",
            '\u{e921}',
            WindowControlArea::Min,
            palette,
        ))
        .child(caption_button(
            "maximize",
            if window.is_maximized() {
                '\u{e923}'
            } else {
                '\u{e922}'
            },
            WindowControlArea::Max,
            palette,
        ))
        .child(caption_button(
            "close",
            '\u{e8bb}',
            WindowControlArea::Close,
            palette,
        ))
}

fn caption_button(
    id: &'static str,
    glyph: char,
    area: WindowControlArea,
    palette: &ThemePalette,
) -> gpui_kit::Stateful<Div> {
    let hover = crate::motion::hover_bg(palette);
    let is_close = matches!(area, WindowControlArea::Close);
    div()
        .id(id)
        .window_control_area(area)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(px(46.))
        .h_full()
        .font_family("Segoe Fluent Icons")
        .text_size(px(10.))
        .hover(move |style| {
            if is_close {
                style
                    .bg(rgb(Color::WINDOWS_CLOSE_HOVER.rgb()))
                    .text_color(rgb(Color::WHITE.rgb()))
            } else {
                style.bg(hover)
            }
        })
        .active(move |style| {
            if is_close {
                style
                    .bg(rgb(Color::WINDOWS_CLOSE_PRESSED.rgb()))
                    .text_color(rgb(Color::WHITE.rgb()))
            } else {
                style.opacity(0.9)
            }
        })
        .child(glyph.to_string())
}
