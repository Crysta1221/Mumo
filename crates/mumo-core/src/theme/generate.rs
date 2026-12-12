use std::collections::BTreeMap;

use super::{
    Color, ColorScheme, Oklch, ThemePalette, ThemeParameters, ThemeToken,
    contrast::{min_contrast, nudged, with_contrast},
    contrast_ratio,
    oklch::{mix, shift},
    space_palette,
};

pub type ColorInput = BTreeMap<ThemeToken, Color>;

pub(super) fn fill_control_colors(palette: &mut ThemePalette, input: &ColorInput) {
    use ThemeToken::*;
    for (token, color) in [
        (InputBackground, mix(palette.card, palette.foreground, 0.07)),
        (PrimaryHover, mix(palette.primary, palette.background, 0.16)),
        (
            SecondaryHover,
            mix(palette.secondary, palette.foreground, 0.08),
        ),
    ] {
        if !input.contains_key(&token) {
            palette.set(token, color);
        }
    }
}

pub fn generate_palette(parameters: ThemeParameters, scheme: ColorScheme) -> ThemePalette {
    let ThemeParameters { hue, chroma, tint } = parameters.normalized();
    let color = |l, c: f64| {
        Oklch {
            l,
            c: (c * 10000.).round() / 10000.,
            h: (hue * 10.).round() / 10.,
        }
        .to_color()
    };
    let mut palette = space_palette(scheme);
    if scheme.is_dark() {
        palette.background = color(0.21, tint * 1.35);
        palette.content = color(0.245, tint * 1.45);
        palette.card = color(0.28, tint * 1.55);
        palette.primary = color(0.81, chroma * 1.4);
        palette.primary_foreground = color(0.21, chroma * 1.2);
        palette.secondary = color(0.33, tint * 1.7);
        palette.secondary_foreground = color(0.935, tint * 0.6);
        palette.muted = palette.content;
        palette.muted_foreground = color(0.76, tint * 1.65);
        palette.accent = color(0.365, chroma * 1.2);
        palette.accent_foreground = color(0.91, chroma * 0.9);
        palette.border = color(0.345, tint * 1.65);
        palette.input = color(0.405, tint * 1.8);
        palette.sidebar_accent = color(0.28, chroma * 1.1);
        palette.sidebar_border = color(0.24, tint * 1.3);
    } else {
        palette.background = color(0.969, tint * 0.6);
        palette.content = Color::WHITE;
        palette.card = Color::WHITE;
        palette.primary = color(0.39, chroma * 1.45);
        palette.primary_foreground = color(0.99, tint * 0.2);
        palette.secondary = color(0.935, tint * 1.15);
        palette.secondary_foreground = color(0.27, tint * 1.6);
        palette.muted = color(0.945, tint * 0.85);
        palette.muted_foreground = color(0.47, tint * 1.8);
        palette.accent = color(0.89, chroma * 0.95);
        palette.accent_foreground = color(0.27, chroma * 1.5);
        palette.border = color(0.885, tint * 1.1);
        palette.input = color(0.83, tint * 1.25);
        palette.sidebar_accent = Color::WHITE;
        palette.sidebar_border = palette.input;
    }
    palette.popover = palette.card;
    palette.ring = palette.primary;
    palette.sidebar = palette.background;
    palette.sidebar_primary = palette.primary;
    palette.sidebar_primary_foreground = palette.primary_foreground;
    palette.sidebar_accent_foreground = palette.accent_foreground;
    palette.sidebar_ring = palette.ring;
    fill_control_colors(&mut palette, &ColorInput::new());
    palette
}

pub(super) fn resolve_side(
    input: &ColorInput,
    scheme: ColorScheme,
    warnings: &mut Vec<String>,
) -> ColorInput {
    use ThemeToken::*;

    let dark = scheme.is_dark();
    let mut palette = space_palette(scheme);
    for (&token, &color) in input {
        palette.set(token, color);
    }
    let bg = palette.background;
    let fill = |palette: &mut ThemePalette, token, color| {
        if !input.contains_key(&token) {
            palette.set(token, color);
        }
    };
    fill(
        &mut palette,
        Content,
        shift(bg, if dark { 0.035 } else { 0.02 }),
    );
    let content = palette.content;
    fill(
        &mut palette,
        Card,
        if dark {
            shift(bg, 0.07)
        } else {
            shift(content, 0.02)
        },
    );
    let card = palette.card;
    fill(&mut palette, Popover, card);
    fill(
        &mut palette,
        Secondary,
        shift(bg, if dark { 0.12 } else { -0.063 }),
    );
    fill(
        &mut palette,
        Muted,
        shift(bg, if dark { 0.035 } else { -0.033 }),
    );
    let primary = Oklch::from_color(palette.primary);
    fill(
        &mut palette,
        Accent,
        Oklch {
            l: Oklch::from_color(bg).l + if dark { 0.15 } else { -0.09 },
            c: (primary.c * 0.6).min(0.1),
            h: primary.h,
        }
        .to_color(),
    );
    fill(&mut palette, Sidebar, bg);
    fill(
        &mut palette,
        SidebarAccent,
        if dark { card } else { content },
    );

    let surfaces = [bg, card, palette.popover].map(|color| Oklch::from_color(color).l);
    let label = scheme.label();
    for (token, delta) in [(Muted, 0.03), (Secondary, 0.05), (Accent, 0.08)] {
        let previous = palette.get(token);
        let distance = |color| {
            let lightness = Oklch::from_color(color).l;
            surfaces
                .iter()
                .map(|surface| (surface - lightness).abs())
                .fold(f64::INFINITY, f64::min)
        };
        let updated = nudged(previous, bg, |color| distance(color) >= delta);
        palette.set(token, updated);
        if input.contains_key(&token) && previous != updated {
            warnings.push(format!(
                "{label}: {} が背景やカードと近すぎた（明度差 {:.3}）ため、明度を {:.3} から {:.3} に調整しました",
                token.name(), distance(previous), Oklch::from_color(previous).l, Oklch::from_color(updated).l,
            ));
        }
    }

    let mut fix =
        |palette: &mut ThemePalette, token: ThemeToken, against: &[ThemeToken], target, line| {
            let surfaces: Vec<_> = against.iter().map(|&token| palette.get(token)).collect();
            let before = palette.get(token);
            let after = if line {
                nudged(before, surfaces[0], |color| {
                    min_contrast(color, &surfaces) >= target
                })
            } else {
                with_contrast(before, &surfaces, target)
            };
            palette.set(token, after);
            if input.contains_key(&token) && before != after {
                warnings.push(format!(
                    "{label}: {} のコントラストを {:.2}:1 から {:.2}:1 に調整しました",
                    token.name(),
                    min_contrast(before, &surfaces),
                    min_contrast(after, &surfaces),
                ));
            }
        };
    fix(&mut palette, Primary, &[Background, Content], 3., false);
    fix(
        &mut palette,
        Foreground,
        &[Background, Content, Card, Popover, Sidebar, Muted],
        4.5,
        false,
    );

    let primary = palette.primary;
    let foreground = palette.foreground;
    let on_primary = if contrast_ratio(bg, primary) >= 4.5 {
        bg
    } else if contrast_ratio(Color::WHITE, primary) >= contrast_ratio(Color::BLACK, primary) {
        Color::WHITE
    } else {
        Color::BLACK
    };
    fill(&mut palette, PrimaryForeground, on_primary);
    for token in [
        CardForeground,
        PopoverForeground,
        SecondaryForeground,
        AccentForeground,
        SidebarForeground,
    ] {
        fill(&mut palette, token, foreground);
    }
    fill(&mut palette, MutedForeground, mix(foreground, bg, 0.35));
    fill(
        &mut palette,
        Border,
        mix(bg, foreground, if dark { 0.15 } else { 0.12 }),
    );
    fill(
        &mut palette,
        Input,
        mix(bg, foreground, if dark { 0.22 } else { 0.20 }),
    );
    let surfaces = [Background, Content, Card, Popover, Sidebar];
    fix(&mut palette, Border, &surfaces, 1.25, true);
    fix(&mut palette, Input, &surfaces, 1.5, true);
    fill_control_colors(&mut palette, input);
    fill(&mut palette, Ring, primary);
    fix(&mut palette, Ring, &[Background, Content], 3., false);
    let ThemePalette {
        primary_foreground,
        accent_foreground,
        border,
        ring,
        ..
    } = palette;
    fill(&mut palette, SidebarPrimary, primary);
    fill(&mut palette, SidebarPrimaryForeground, primary_foreground);
    fill(&mut palette, SidebarAccentForeground, accent_foreground);
    fill(&mut palette, SidebarBorder, border);
    fix(&mut palette, SidebarBorder, &[Sidebar], 1.25, true);
    fill(&mut palette, SidebarRing, ring);

    for (token, against) in [
        (CardForeground, &[Card][..]),
        (PopoverForeground, &[Popover]),
        (SidebarForeground, &[Sidebar]),
        (PrimaryForeground, &[Primary, PrimaryHover]),
        (SecondaryForeground, &[Secondary, SecondaryHover]),
        (AccentForeground, &[Accent]),
        (MutedForeground, &[Background, Content, Card, Muted]),
        (Destructive, &[Background, Content]),
        (SidebarPrimaryForeground, &[SidebarPrimary]),
        (SidebarAccentForeground, &[SidebarAccent]),
    ] {
        fix(&mut palette, token, against, 4.5, false);
    }
    ThemeToken::ALL
        .iter()
        .map(|&token| (token, palette.get(token)))
        .collect()
}

pub(super) fn generator_parameters(colors: &ColorInput, scheme: ColorScheme) -> ThemeParameters {
    let primary = Oklch::from_color(colors[&ThemeToken::Primary]);
    let bg = Oklch::from_color(colors[&ThemeToken::Background]);
    ThemeParameters {
        hue: (if primary.c < 0.02 { bg.h } else { primary.h }).round(),
        chroma: (primary.c / 1.4).clamp(0.01, 0.2),
        tint: (bg.c / if scheme.is_dark() { 1.35 } else { 0.65 }).min(0.06),
    }
}
