use std::time::Duration;

use gpui_kit::{
    App, Context, Hsla, Rgba,
    base::{
        ScrollbarMode, ScrollbarMotion, ScrollbarStyles, ScrollbarTheme, ScrollbarThumbStyle,
        ShadowTokens, Theme, ThemeAppearance,
        input::{InputBaseState, InputEditorStyle, InputModeKind, InputState, TextareaState},
    },
    hsla, px, rgb, transparent_black,
};
use mumo_core::theme::{Color, ColorScheme, ThemePalette, contrast_ratio};

use crate::{MumoTheme, motion::rgba_alpha};

pub(crate) fn init_text_selection(cx: &App) {
    cx.observe_new::<InputState>(observe_input_selection)
        .detach();
    cx.observe_new::<TextareaState>(observe_input_selection)
        .detach();
}

fn observe_input_selection<M: InputModeKind>(
    input: &mut InputBaseState<M>,
    _: Option<&mut gpui_kit::Window>,
    cx: &mut Context<InputBaseState<M>>,
) {
    sync_input_selection(input, cx);
    let listener = cx.observe_global::<Theme>(sync_input_selection);
    cx.on_release(move |_, _| drop(listener)).detach();
}

fn sync_input_selection<M: InputModeKind>(
    input: &mut InputBaseState<M>,
    cx: &mut Context<InputBaseState<M>>,
) {
    let selection = Theme::global(cx).tokens.colors.selection;
    // GPUI's editable controls fall back to accent, while selectable labels use selection.
    input.set_editor_style(InputEditorStyle {
        selection,
        ..InputEditorStyle::default()
    });
    cx.notify();
}

fn selection_surfaces(palette: &ThemePalette) -> [(Color, Color); 5] {
    [
        (palette.input_background, palette.foreground),
        (palette.content, palette.foreground),
        (palette.background, palette.foreground),
        (palette.card, palette.card_foreground),
        (palette.popover, palette.popover_foreground),
    ]
}

fn composite_selection(background: Color, selection: Hsla) -> Color {
    Color::new(u32::from(rgb(background.rgb()).blend(Rgba::from(selection))) >> 8)
}

fn text_selection_color(palette: &ThemePalette) -> Hsla {
    const TEXT_CONTRAST: f64 = 4.5;
    const BACKGROUND_CONTRAST: f64 = 1.6;

    let surfaces = selection_surfaces(palette);
    let mut best_score = 0.0;
    let mut best = rgba_alpha(palette.primary, 0.4);
    // Prefer the strongest primary tint that leaves the selected text readable. Fall back to
    // the foreground tint when the primary is too close to the theme's own surfaces.
    for tint in [palette.primary, palette.foreground] {
        for step in (4..=12).rev() {
            let selection = rgba_alpha(tint, step as f32 / 20.0);
            let score = surfaces
                .iter()
                .fold(f64::INFINITY, |score, &(background, text)| {
                    let selected = composite_selection(background, selection);
                    let text_score = contrast_ratio(text, selected) / TEXT_CONTRAST;
                    let background_score =
                        contrast_ratio(background, selected) / BACKGROUND_CONTRAST;
                    score.min(text_score).min(background_score)
                });
            if score >= 1.0 {
                return selection;
            }
            if score > best_score {
                best_score = score;
                best = selection;
            }
        }
    }
    best
}

/// Sync Mumo's active OKLCH-derived palette and color scheme into both `MumoTheme`
/// and `gpui_kit::base::Theme` so `Input`, `Textarea`, `SelectableText`, and `Scrollbar`
/// match Mumo's active colors, shadows, and rounded hover scrollbars.
pub fn sync_base_theme(palette: &ThemePalette, scheme: ColorScheme, cx: &mut App) {
    cx.set_global(MumoTheme(*palette));

    let appearance = if scheme.is_dark() {
        ThemeAppearance::Dark
    } else {
        ThemeAppearance::Light
    };
    let destructive_fg = if contrast_ratio(palette.destructive, Color::WHITE)
        >= contrast_ratio(palette.destructive, Color::new(0x111111))
    {
        Color::WHITE
    } else {
        Color::new(0x111111)
    };
    let shadow_alpha = if scheme.is_dark() { 0.32 } else { 0.10 };
    let scrollbar_thumb = |style: ScrollbarThumbStyle| {
        style
            .width(px(7.))
            .inset(px(1.))
            .radius(px(999.))
            .bg(color_hsla(palette.border))
    };

    let theme = Theme::global_mut(cx);
    theme.appearance = appearance;
    theme.tokens.colors.background = color_hsla(palette.background);
    theme.tokens.colors.foreground = color_hsla(palette.foreground);
    theme.tokens.colors.surface = color_hsla(palette.card);
    theme.tokens.colors.surface_foreground = color_hsla(palette.card_foreground);
    theme.tokens.colors.primary = color_hsla(palette.primary);
    theme.tokens.colors.primary_foreground = color_hsla(palette.primary_foreground);
    theme.tokens.colors.secondary = color_hsla(palette.secondary);
    theme.tokens.colors.secondary_foreground = color_hsla(palette.secondary_foreground);
    theme.tokens.colors.muted = color_hsla(palette.muted);
    theme.tokens.colors.muted_foreground = color_hsla(palette.muted_foreground);
    theme.tokens.colors.accent = color_hsla(palette.accent);
    theme.tokens.colors.accent_foreground = color_hsla(palette.accent_foreground);
    theme.tokens.colors.destructive = color_hsla(palette.destructive);
    theme.tokens.colors.destructive_foreground = color_hsla(destructive_fg);
    theme.tokens.colors.border = color_hsla(palette.border);
    theme.tokens.colors.input = color_hsla(palette.input);
    theme.tokens.colors.ring = color_hsla(palette.ring);
    theme.tokens.colors.selection = text_selection_color(palette);
    theme.tokens.shadow = ShadowTokens::elevations(hsla(0., 0., 0., shadow_alpha));

    theme.scrollbar = ScrollbarTheme::new()
        .with_mode(ScrollbarMode::Hover)
        .with_motion(
            ScrollbarMotion::default()
                .with_idle(Duration::from_millis(500))
                .with_enter(Duration::from_millis(150))
                .with_exit(Duration::from_millis(150))
                .with_expand(Duration::ZERO),
        )
        .with_styles(
            ScrollbarStyles::default()
                .track(|s| {
                    s.bg(transparent_black())
                        .border_color(transparent_black())
                        .width(px(10.))
                })
                .thumb(scrollbar_thumb)
                .thumb_hover(scrollbar_thumb)
                .thumb_active(scrollbar_thumb),
        );
}

#[inline]
fn color_hsla(color: Color) -> Hsla {
    rgb(color.rgb()).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mumo_core::theme::PRESETS;

    #[test]
    fn selection_keeps_text_readable_and_distinct_from_preset_surfaces() {
        for preset in PRESETS {
            for scheme in [ColorScheme::Light, ColorScheme::Dark] {
                let palette = preset.palette(scheme);
                let selection = text_selection_color(&palette);
                for (background, text) in selection_surfaces(&palette) {
                    let selected = composite_selection(background, selection);
                    assert!(
                        contrast_ratio(background, selected) >= 1.6,
                        "{} {scheme:?}",
                        preset.name
                    );
                    assert!(
                        contrast_ratio(text, selected) >= 4.5,
                        "{} {scheme:?}",
                        preset.name
                    );
                }
            }
        }
    }

    #[test]
    fn selection_uses_a_visible_tint_when_primary_matches_the_background() {
        let mut palette = PRESETS[0].palette(ColorScheme::Dark);
        palette.primary = palette.input_background;
        let selected =
            composite_selection(palette.input_background, text_selection_color(&palette));
        assert!(contrast_ratio(palette.input_background, selected) >= 1.6);
        assert!(contrast_ratio(palette.foreground, selected) >= 4.5);
    }
}
