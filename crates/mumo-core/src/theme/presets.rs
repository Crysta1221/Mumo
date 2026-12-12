use super::{
    ColorInput, ColorScheme, Theme, ThemePalette, ThemeParameters, generate_palette, space_palette,
};

pub const DEFAULT_THEME_ID: &str = "space";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemePreset {
    pub id: &'static str,
    pub name: &'static str,
    pub parameters: ThemeParameters,
}

impl ThemePreset {
    const fn new(id: &'static str, name: &'static str, hue: f64, chroma: f64, tint: f64) -> Self {
        Self {
            id,
            name,
            parameters: ThemeParameters { hue, chroma, tint },
        }
    }

    pub fn palette(self, scheme: ColorScheme) -> ThemePalette {
        if self.id == DEFAULT_THEME_ID {
            space_palette(scheme)
        } else {
            generate_palette(self.parameters, scheme)
        }
    }

    pub fn to_theme(self) -> Theme {
        Theme {
            id: self.id.into(),
            name: self.name.into(),
            parameters: self.parameters,
            source: None,
            author: String::new(),
            description: String::new(),
            light: ColorInput::new(),
            dark: ColorInput::new(),
            light_overrides: ColorInput::new(),
            dark_overrides: ColorInput::new(),
        }
    }
}

pub const PRESETS: [ThemePreset; 6] = [
    ThemePreset::new("space", "Space", 258., 0.035, 0.015),
    ThemePreset::new("washi", "Parchment", 75., 0.045, 0.018),
    ThemePreset::new("grove", "Forest", 152., 0.055, 0.015),
    ThemePreset::new("ocean", "Ocean", 215., 0.055, 0.016),
    ThemePreset::new("ember", "Amber", 38., 0.06, 0.016),
    ThemePreset::new("iris", "Iris", 285., 0.055, 0.016),
];

pub fn preset(id: &str) -> Option<&'static ThemePreset> {
    PRESETS.iter().find(|theme| theme.id == id)
}
