mod contrast;
mod generate;
mod oklch;
mod parse;
mod presets;
mod tokens;

pub mod background_image;
pub mod marketplace;

pub use generate::{ColorInput, generate_palette};
pub use oklch::{Oklch, contrast_ratio};
pub use parse::{ThemeImport, parse_theme, strip_jsonc};
pub use presets::{DEFAULT_THEME_ID, PRESETS, ThemePreset, preset};
pub use tokens::{
    Color, ColorScheme, StatusColor, StatusColors, ThemePalette, ThemeToken, mode_palette,
    space_palette,
};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub struct ThemeParameters {
    pub hue: f64,
    pub chroma: f64,
    pub tint: f64,
}

impl ThemeParameters {
    pub(crate) fn normalized(self) -> Self {
        Self {
            hue: if self.hue.is_finite() {
                self.hue.rem_euclid(360.)
            } else {
                0.
            },
            chroma: finite_clamp(self.chroma, 0.01, 0.2),
            tint: finite_clamp(self.tint, 0., 0.06),
        }
    }
}

fn finite_clamp(value: f64, min: f64, max: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        min
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeSource {
    Mumo,
    VsCode,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Theme {
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub parameters: ThemeParameters,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ThemeSource>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "ColorInput::is_empty")]
    pub light: ColorInput,
    #[serde(default, skip_serializing_if = "ColorInput::is_empty")]
    pub dark: ColorInput,
    #[serde(
        rename = "lightOverrides",
        default,
        skip_serializing_if = "ColorInput::is_empty"
    )]
    pub light_overrides: ColorInput,
    #[serde(
        rename = "darkOverrides",
        default,
        skip_serializing_if = "ColorInput::is_empty"
    )]
    pub dark_overrides: ColorInput,
}

impl Theme {
    pub fn palette(&self, scheme: ColorScheme) -> ThemePalette {
        if self.id == DEFAULT_THEME_ID && self.source.is_none() {
            return space_palette(scheme);
        }
        let (input, overrides) = match scheme {
            ColorScheme::Light => (&self.light, &self.light_overrides),
            ColorScheme::Dark => (&self.dark, &self.dark_overrides),
        };
        let mut palette = generate_palette(self.parameters, scheme);
        if !input.is_empty() {
            for (&key, &color) in input {
                palette.set(key, color);
            }
            generate::fill_control_colors(&mut palette, input);
        }
        for (&key, &color) in overrides {
            palette.set(key, color);
        }
        palette
    }
}
