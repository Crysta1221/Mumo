//! Decorative onboarding illustrations. Controls and text are rendered by GPUI.

use std::{cell::RefCell, sync::Arc};

use gpui_kit::{
    Div, FontWeight, IntoElement, ParentElement, RenderImage, SharedString, Styled, div, img, px,
    rgb,
};
use mumo_core::theme::{Color, ColorScheme, PRESETS, ThemePalette, contrast_ratio};

use crate::{
    assets::{PhosphorIcon as I, app_icon_image, icon, rasterize_svg},
    components::{AvatarMood, AvatarVariant, assistant_avatar},
    providers::presets::ProviderPreset,
    settings::parts::provider_logo,
    typography::TextRole,
};

pub(super) enum OnboardingArt {
    Appearance {
        selected_preset: usize,
    },
    Provider,
    Models {
        label: SharedString,
        /// The provider's preset ID, when known.
        logo: Option<&'static str>,
    },
    Snapshot,
    Confirm,
    Setup,
    RequiredFailure,
    OptionalFailure,
    AuthFailure,
    EmptyModels,
}

pub(super) fn render_art(kind: OnboardingArt, palette: &ThemePalette) -> Div {
    render_art_in_slot(kind, palette, 156.)
}

pub(super) fn render_art_in_slot(kind: OnboardingArt, palette: &ThemePalette, height: f32) -> Div {
    let scale = (height / 136.).min(1.);
    let illustration = match kind {
        OnboardingArt::Appearance { selected_preset } => appearance(selected_preset, scale),
        OnboardingArt::Provider => providers(palette, height),
        OnboardingArt::Models { label, logo } => models(label, logo, palette, scale),
        OnboardingArt::Snapshot => snapshot(palette, scale),
        OnboardingArt::Confirm => package(
            palette,
            (height * 240. / 172.).min(144.),
            I::Check,
            palette.status.good.color,
        ),
        OnboardingArt::Setup => package(palette, 216., I::DownloadSimple, palette.primary),
        OnboardingArt::RequiredFailure => {
            package(palette, 216., I::Warning, palette.status.bad.color)
        }
        OnboardingArt::OptionalFailure => {
            package(palette, 216., I::Warning, palette.status.warn.color)
        }
        OnboardingArt::AuthFailure => div()
            .text_color(rgb(palette.status.bad.color.rgb()))
            .child(icon(I::Plug, 36.)),
        OnboardingArt::EmptyModels => div()
            .text_color(rgb(palette.muted_foreground.rgb()))
            .child(icon(I::Cpu, 36.)),
    };
    div().w_full().flex().justify_center().child(illustration)
}

#[derive(Clone, Copy)]
enum Plate {
    Appearance,
    Models,
    Snapshot,
    Package,
}

impl Plate {
    const fn svg(self) -> &'static str {
        match self {
            Self::Appearance => include_str!("../../../../assets/onboarding/appearance.svg.in"),
            Self::Models => include_str!("../../../../assets/onboarding/model.svg.in"),
            Self::Snapshot => include_str!("../../../../assets/onboarding/snapshot.svg.in"),
            Self::Package => include_str!("../../../../assets/onboarding/setup.svg.in"),
        }
    }

    const fn view_box(self) -> (u32, u32) {
        match self {
            Self::Appearance | Self::Models | Self::Snapshot => (260, 136),
            Self::Package => (240, 172),
        }
    }
}

type CachedPlate = (String, Arc<RenderImage>);

thread_local! {
    // At most one raster per illustration. Theme transitions do not grow this cache.
    static PLATES: RefCell<[Option<CachedPlate>; 4]> = const { RefCell::new([None, None, None, None]) };
}

fn plate_source(plate: Plate, token: impl Fn(&str) -> Option<Color>) -> Option<String> {
    let template = plate.svg();
    let mut svg = String::with_capacity(template.len());
    for (index, part) in template.split('@').enumerate() {
        if index % 2 == 0 {
            svg.push_str(part);
        } else {
            use std::fmt::Write as _;
            write!(svg, "{}", token(part)?).ok()?;
        }
    }
    Some(svg)
}

fn plate(plate: Plate, width: f32, token: impl Fn(&str) -> Option<Color>) -> Div {
    let (w, h) = plate.view_box();
    let height = width * h as f32 / w as f32;
    let base = div().relative().w(px(width)).h(px(height)).flex_shrink_0();
    let Some(source) = plate_source(plate, token) else {
        return base;
    };
    let raster = PLATES.with_borrow_mut(|cache| {
        let slot = &mut cache[plate as usize];
        if let Some((previous, image)) = slot
            && *previous == source
        {
            return Some(image.clone());
        }
        let image = rasterize_svg(source.as_bytes(), w * 2, h * 2)?;
        *slot = Some((source, image.clone()));
        Some(image)
    });
    match raster {
        Some(image) => base.child(img(image).absolute().top_0().left_0().size_full()),
        None => base,
    }
}

fn at(x: f32, y: f32) -> Div {
    div().absolute().left(px(x)).top(px(y))
}

fn disk(x: f32, y: f32, diameter: f32, fill: Color) -> Div {
    at(x, y)
        .size(px(diameter))
        .rounded_full()
        .bg(rgb(fill.rgb()))
        .flex()
        .items_center()
        .justify_center()
}

fn appearance(index: usize, scale: f32) -> Div {
    let dark = PRESETS[0].palette(ColorScheme::Dark);
    let light = PRESETS[0].palette(ColorScheme::Light);
    let selected = PRESETS.get(index).copied().unwrap_or(PRESETS[0]);
    let accent = selected.palette(ColorScheme::Dark).primary;
    let diagram = plate(Plate::Appearance, 260. * scale, |name| {
        Some(match name {
            "dark-background" => dark.background,
            "dark-card" => dark.card,
            "dark-fg" => dark.foreground,
            "dark-ghost" => dark.primary,
            "dark-ink" => dark.primary_foreground,
            "dark-muted" => dark.secondary,
            "light-card" => light.card,
            "light-muted" => light.secondary,
            "light-fg" => light.foreground,
            "light-outline" => light.muted_foreground,
            "light-ghost" => light.primary,
            "light-ink" => light.primary_foreground,
            "preset" => accent,
            _ => return None,
        })
    });
    diagram.children(PRESETS.iter().enumerate().map(|(i, preset)| {
        let swatch = preset.palette(ColorScheme::Dark);
        let elt = disk(
            (67. + 22. * i as f32) * scale,
            100. * scale,
            16. * scale,
            swatch.primary,
        );
        if preset.id == selected.id {
            elt.text_color(rgb(swatch.primary_foreground.rgb()))
                .child(icon(I::Check, 12. * scale))
        } else {
            elt
        }
    }))
}

fn current_color(p: &ThemePalette, name: &str) -> Option<Color> {
    Some(match name {
        "background" => p.background,
        "border" => p.border,
        "card" => p.card,
        "fg" => p.card_foreground,
        "ghost-ink" | "primary-fg" => p.primary_foreground,
        "muted" => p.muted,
        "muted-fg" => p.muted_foreground,
        "primary" => p.primary,
        "ring" => p.ring,
        "secondary" => p.secondary,
        _ => return None,
    })
}

fn providers(p: &ThemePalette, height: f32) -> Div {
    let scale = (height / 168.).min(334. / 360.);
    let mut diagram = div()
        .relative()
        .w(px(360. * scale))
        .h(px(height))
        .flex_shrink_0();
    let providers = [
        ("gemini", 56., 84.),
        ("chatgpt-oauth", 78., 42.),
        (mumo_core::byok::MANAGED_LOCAL_PROVIDER_ID, 142., 21.),
        ("anthropic", 218., 21.),
        ("groq", 282., 42.),
        ("lmstudio", 304., 84.),
        ("ollama", 282., 126.),
        ("openai", 218., 147.),
        ("xai", 142., 147.),
        ("gateway", 78., 126.),
    ];
    diagram = if let Some(app_icon) = app_icon_image() {
        diagram.child(
            at(143. * scale, 47. * scale)
                .size(px(74. * scale))
                .child(img(app_icon).size_full()),
        )
    } else {
        diagram.child(at(143. * scale, 47. * scale).child(assistant_avatar(
            "onboarding-provider-art-avatar",
            AvatarVariant::Ghost,
            AvatarMood::Neutral,
            74. * scale,
        )))
    };
    diagram.children(providers.into_iter().filter_map(|(id, x, y)| {
        let preset = ProviderPreset::by_id(id)?;
        Some(
            disk((x - 16.) * scale, (y - 16.) * scale, 32. * scale, p.card).child(provider_logo(
                id,
                preset.kind,
                19. * scale,
                p,
            )),
        )
    }))
}

fn models(label: SharedString, logo: Option<&str>, p: &ThemePalette, scale: f32) -> Div {
    let mark = match logo.and_then(ProviderPreset::by_id) {
        Some(preset) => provider_logo(preset.preset_id, preset.kind, 18. * scale, p),
        None => icon(I::Desktop, 18. * scale).into_any_element(),
    };
    plate(Plate::Models, 260. * scale, |key| current_color(p, key)).child(
        at(61. * scale, 11. * scale)
            .h(px(22. * scale))
            .w(px(139. * scale))
            .flex()
            .items_center()
            .gap(px(6. * scale))
            .text_color(rgb(p.card_foreground.rgb()))
            .child(mark)
            .child(
                TextRole::Label
                    .apply_scaled(div(), scale)
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label),
            ),
    )
}

fn snapshot(p: &ThemePalette, scale: f32) -> Div {
    plate(Plate::Snapshot, 260. * scale, |key| current_color(p, key))
        .child(
            TextRole::SectionHeading
                .apply_scaled(at(46. * scale, 45. * scale), scale)
                .w(px(88. * scale))
                .h(px(31. * scale))
                .flex()
                .items_center()
                .justify_center()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.card_foreground.rgb()))
                .child(ui_text!("onboarding.snapshot.art_source")),
        )
        .child(
            TextRole::SectionHeading
                .apply_scaled(at(111. * scale, 90. * scale), scale)
                .h(px(40. * scale))
                .w(px(128. * scale))
                .flex()
                .items_center()
                .gap(px(10. * scale))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.primary_foreground.rgb()))
                .child(icon(I::Translate, 20. * scale))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(ui_text!("onboarding.snapshot.art_translation")),
                ),
        )
}

fn package(p: &ThemePalette, width: f32, symbol: I, color: Color) -> Div {
    let scale = width / 240.;
    let ink = if contrast_ratio(p.background, color) >= contrast_ratio(p.foreground, color) {
        p.background
    } else {
        p.foreground
    };
    plate(Plate::Package, width, |key| current_color(p, key)).child(
        disk(171. * scale, 105. * scale, 62. * scale, p.background).child(
            div()
                .size(px(56. * scale))
                .rounded_full()
                .bg(rgb(color.rgb()))
                .text_color(rgb(ink.rgb()))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(symbol, 36. * scale)),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn illustration_templates_rasterize_in_each_scheme() {
        for scheme in [ColorScheme::Dark, ColorScheme::Light] {
            let palette = PRESETS[0].palette(scheme);
            for template in [
                Plate::Appearance,
                Plate::Models,
                Plate::Snapshot,
                Plate::Package,
            ] {
                let image = plate_source(template, |token| match template {
                    Plate::Appearance => Some(palette.primary),
                    _ => current_color(&palette, token),
                })
                .expect("every template color has a semantic token");
                let (w, h) = template.view_box();
                assert!(rasterize_svg(image.as_bytes(), w, h).is_some());
            }
        }
    }
}
