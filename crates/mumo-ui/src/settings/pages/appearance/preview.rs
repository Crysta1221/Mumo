use super::*;

fn app_preview(swatch: Swatch) -> gpui_kit::Div {
    let sidebar_line = rgb(mix_color_oklch(swatch.bg, swatch.accent, 0.20).rgb());
    let line = rgb(mix_color_oklch(swatch.surface, swatch.accent, 0.20).rgb());
    let bubble = rgb(mix_color_oklch(swatch.surface, swatch.accent, 0.35).rgb());
    let accent = rgb(swatch.accent.rgb());

    div()
        .flex()
        .w_full()
        .h_full()
        .rounded(px(9.))
        .bg(rgb(swatch.bg.rgb()))
        .child(
            div()
                .flex()
                .flex_col()
                .w(gpui_kit::relative(0.28))
                .gap(px(5.))
                .px(px(6.))
                .py(px(8.))
                .child(
                    div()
                        .h(px(6.))
                        .w(gpui_kit::relative(0.8))
                        .rounded_full()
                        .bg(accent),
                )
                .child(div().h(px(4.)).w_full().rounded_full().bg(sidebar_line))
                .child(
                    div()
                        .h(px(4.))
                        .w(gpui_kit::relative(0.75))
                        .rounded_full()
                        .bg(sidebar_line),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(5.))
                .my(px(6.))
                .mr(px(6.))
                .p(px(6.))
                .rounded(px(7.))
                .bg(rgb(swatch.surface.rgb()))
                .child(
                    div()
                        .h(px(8.))
                        .w(gpui_kit::relative(0.5))
                        .self_end()
                        .rounded_full()
                        .bg(bubble),
                )
                .child(
                    div()
                        .h(px(6.))
                        .w(gpui_kit::relative(0.82))
                        .rounded_full()
                        .bg(line),
                )
                .child(
                    div()
                        .h(px(6.))
                        .w(gpui_kit::relative(0.60))
                        .rounded_full()
                        .bg(line),
                )
                .child(
                    div()
                        .mt_auto()
                        .flex()
                        .items_center()
                        .justify_end()
                        .h(px(14.))
                        .px(px(3.))
                        .rounded_full()
                        .bg(rgb(swatch.bg.rgb()))
                        .border_1()
                        .border_color(line)
                        .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(accent)),
                ),
        )
}

pub(crate) fn mode_preview(
    mode: &str,
    swatches: ThemeSwatches,
    palette: &ThemePalette,
) -> gpui_kit::Div {
    let ring = rgba_alpha(palette.foreground, 0.12);
    if mode == "light" {
        return div()
            .relative()
            .w_full()
            .aspect_ratio(1.6)
            .rounded(px(10.))
            .overflow_hidden()
            .border_1()
            .border_color(ring)
            .child(app_preview(swatches.light));
    }
    if mode == "dark" {
        return div()
            .relative()
            .w_full()
            .aspect_ratio(1.6)
            .rounded(px(10.))
            .overflow_hidden()
            .border_1()
            .border_color(ring)
            .child(app_preview(swatches.dark));
    }
    // Clip both palettes to half of the same full-width window preview.
    div()
        .relative()
        .w_full()
        .aspect_ratio(1.6)
        .rounded(px(10.))
        .overflow_hidden()
        .border_1()
        .border_color(ring)
        .child(
            div()
                .flex()
                .w_full()
                .h_full()
                .child(
                    div()
                        .w(gpui_kit::relative(0.5))
                        .h_full()
                        .overflow_hidden()
                        .child(
                            div()
                                .w(gpui_kit::relative(2.0))
                                .h_full()
                                .flex_shrink_0()
                                .child(app_preview(swatches.light)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .w(gpui_kit::relative(0.5))
                        .h_full()
                        .overflow_hidden()
                        .child(
                            div()
                                .w(gpui_kit::relative(2.0))
                                .h_full()
                                .flex_shrink_0()
                                .child(app_preview(swatches.dark)),
                        ),
                ),
        )
}
