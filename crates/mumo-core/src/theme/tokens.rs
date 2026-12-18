use crate::storage::Mode;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

use super::Oklch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorScheme {
    Light,
    Dark,
}

impl ColorScheme {
    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Light => "ライト",
            Self::Dark => "ダーク",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color(u32);

impl Color {
    pub const BLACK: Self = Self(0x000000);
    pub const WHITE: Self = Self(0xffffff);
    pub const WINDOWS_CLOSE_HOVER: Self = Self(0xe81123);
    pub const WINDOWS_CLOSE_PRESSED: Self = Self(0xc50f1f);

    pub const fn new(rgb: u32) -> Self {
        Self(rgb & 0xffffff)
    }

    pub const fn rgb(self) -> u32 {
        self.0
    }

    pub(super) fn from_rgb(components: [f64; 3]) -> Self {
        let [r, g, b] = components.map(|component| (component.clamp(0., 1.) * 255.).round() as u32);
        Self((r << 16) | (g << 8) | b)
    }

    pub(super) fn components(self) -> [f64; 3] {
        [16, 8, 0].map(|shift| f64::from((self.0 >> shift) & 0xff) / 255.)
    }

    pub(super) fn parse_hex(hex: &str) -> Option<(Self, f64)> {
        let hex = hex.strip_prefix('#')?;
        let value = u32::from_str_radix(hex, 16).ok()?;
        if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let expand = |value: u32| {
            ((value >> 8) & 15) * 0x110000 + ((value >> 4) & 15) * 0x1100 + (value & 15) * 0x11
        };
        match hex.len() {
            3 => Some((Self(expand(value)), 1.)),
            4 => Some((
                Self(expand(value >> 4)),
                f64::from((value & 15) * 17) / 255.,
            )),
            6 => Some((Self(value), 1.)),
            8 => Some((Self(value >> 8), f64::from(value & 255) / 255.)),
            _ => None,
        }
    }
}

impl fmt::Display for Color {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "#{:06x}", self.0)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let hex = String::deserialize(deserializer)?;
        Self::parse_hex(&hex)
            .filter(|_| hex.len() == 7)
            .map(|(color, _)| color)
            .ok_or_else(|| serde::de::Error::custom("expected a #rrggbb color"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatusColor {
    pub color: Color,
    pub background_alpha: f32,
}

impl StatusColor {
    const fn new(color: u32, background_alpha: f32) -> Self {
        Self {
            color: Color(color),
            background_alpha,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatusColors {
    pub good: StatusColor,
    pub info: StatusColor,
    pub important: StatusColor,
    pub warn: StatusColor,
    pub bad: StatusColor,
}

macro_rules! color_tokens {
    ($($variant:ident => $field:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
        #[serde(rename_all = "camelCase")]
        pub enum ThemeToken {
            $($variant),+
        }

        impl ThemeToken {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub(super) fn name(self) -> String {
                let mut name = format!("{self:?}");
                name[..1].make_ascii_lowercase();
                name
            }
        }

        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct ThemePalette {
            $(pub $field: Color,)+
            pub chart: [Color; 5],
            pub status: StatusColors,
            pub hover_alpha: f32,
            pub hover_strong_alpha: f32,
        }

        impl ThemePalette {
            pub fn get(&self, token: ThemeToken) -> Color {
                match token {
                    $(ThemeToken::$variant => self.$field),+
                }
            }

            pub fn set(&mut self, token: ThemeToken, color: Color) {
                match token {
                    $(ThemeToken::$variant => self.$field = color),+
                }
            }
        }
    };
}

color_tokens! {
    Background => background,
    Foreground => foreground,
    Content => content,
    Card => card,
    CardForeground => card_foreground,
    Popover => popover,
    PopoverForeground => popover_foreground,
    Primary => primary,
    PrimaryForeground => primary_foreground,
    PrimaryHover => primary_hover,
    Secondary => secondary,
    SecondaryForeground => secondary_foreground,
    SecondaryHover => secondary_hover,
    Muted => muted,
    MutedForeground => muted_foreground,
    Accent => accent,
    AccentForeground => accent_foreground,
    Destructive => destructive,
    Border => border,
    Input => input,
    InputBackground => input_background,
    Ring => ring,
    Sidebar => sidebar,
    SidebarForeground => sidebar_foreground,
    SidebarPrimary => sidebar_primary,
    SidebarPrimaryForeground => sidebar_primary_foreground,
    SidebarAccent => sidebar_accent,
    SidebarAccentForeground => sidebar_accent_foreground,
    SidebarBorder => sidebar_border,
    SidebarRing => sidebar_ring,
}

impl ThemePalette {
    pub fn is_dark(&self) -> bool {
        Oklch::from_color(self.background).l < 0.5
    }
}

pub fn space_palette(scheme: ColorScheme) -> ThemePalette {
    if scheme.is_dark() {
        ThemePalette {
            background: Color(0x151a24),
            foreground: Color(0xe6eaf2),
            content: Color(0x1b2230),
            card: Color(0x222a39),
            card_foreground: Color(0xe6eaf2),
            popover: Color(0x222a39),
            popover_foreground: Color(0xe6eaf2),
            primary: Color(0xb9c6e0),
            primary_foreground: Color(0x0f1a30),
            primary_hover: Color(0x98a5ba),
            secondary: Color(0x2c3646),
            secondary_foreground: Color(0xe6eaf2),
            secondary_hover: Color(0x394354),
            muted: Color(0x1b2230),
            muted_foreground: Color(0xa7b2c7),
            accent: Color(0x34415f),
            accent_foreground: Color(0xd6e0f5),
            destructive: Color(0xffb4ab),
            border: Color(0x303a4d),
            input: Color(0x3d485e),
            input_background: Color(0x2c3444),
            ring: Color(0xb9c6e0),
            sidebar: Color(0x151a24),
            sidebar_foreground: Color(0xe6eaf2),
            sidebar_primary: Color(0xb9c6e0),
            sidebar_primary_foreground: Color(0x0f1a30),
            sidebar_accent: Color(0x1f2a40),
            sidebar_accent_foreground: Color(0xd6e0f5),
            sidebar_border: Color(0x1a2130),
            sidebar_ring: Color(0xb9c6e0),
            chart: [0xb9c6e0, 0x7f95c2, 0x9bc46b, 0xd6b25a, 0x9aa5b9].map(Color),
            status: StatusColors {
                good: StatusColor::new(0x8bd47e, 0.16),
                info: StatusColor::new(0x7bb4ff, 0.16),
                important: StatusColor::new(0xb794f4, 0.16),
                warn: StatusColor::new(0xe5c06b, 0.16),
                bad: StatusColor::new(0xff8e86, 0.16),
            },
            hover_alpha: 0.08,
            hover_strong_alpha: 0.13,
        }
    } else {
        ThemePalette {
            background: Color(0xf1f5fb),
            foreground: Color(0x161b26),
            content: Color::WHITE,
            card: Color::WHITE,
            card_foreground: Color(0x161b26),
            popover: Color::WHITE,
            popover_foreground: Color(0x161b26),
            primary: Color(0x34425f),
            primary_foreground: Color::WHITE,
            primary_hover: Color(0x485674),
            secondary: Color(0xe3eaf5),
            secondary_foreground: Color(0x232c3f),
            secondary_hover: Color(0xd8dfeb),
            muted: Color(0xe9edf4),
            muted_foreground: Color(0x505b70),
            accent: Color(0xcfd9ee),
            accent_foreground: Color(0x1f2b45),
            destructive: Color(0xba1a1a),
            border: Color(0xd3dae6),
            input: Color(0xc3ccdb),
            input_background: Color(0xf2f4f8),
            ring: Color(0x34425f),
            sidebar: Color(0xf1f5fb),
            sidebar_foreground: Color(0x161b26),
            sidebar_primary: Color(0x34425f),
            sidebar_primary_foreground: Color::WHITE,
            sidebar_accent: Color::WHITE,
            sidebar_accent_foreground: Color(0x1f2b45),
            sidebar_border: Color(0xc3ccdb),
            sidebar_ring: Color(0x34425f),
            chart: [0x34425f, 0x6f86b3, 0x7ba34a, 0xc9a14a, 0x8a93a6].map(Color),
            status: StatusColors {
                good: StatusColor::new(0x2f855a, 0.14),
                info: StatusColor::new(0x1d63b8, 0.13),
                important: StatusColor::new(0x6b46c1, 0.13),
                warn: StatusColor::new(0xb7791f, 0.15),
                bad: StatusColor::new(0xba1a1a, 0.13),
            },
            hover_alpha: 0.05,
            hover_strong_alpha: 0.09,
        }
    }
}

pub fn mode_palette(mode: Mode, scheme: ColorScheme) -> ThemePalette {
    let h = match mode {
        Mode::Translate => 262.,
        Mode::Talk => 195.,
        Mode::Learn => 62.,
    };
    let color = |l, c| Oklch { l, c, h }.to_color();
    let mut palette = space_palette(scheme);
    if scheme.is_dark() {
        palette.background = color(0.2, 0.015);
        palette.foreground = color(0.94, 0.01);
        palette.card = color(0.26, 0.02);
        palette.primary = color(0.82, 0.07);
        palette.primary_foreground = color(0.22, 0.04);
        palette.secondary = color(0.3, 0.025);
        palette.secondary_foreground = palette.foreground;
        palette.muted = color(0.235, 0.02);
        palette.muted_foreground = color(0.76, 0.03);
        palette.accent = color(0.34, 0.055);
        palette.accent_foreground = color(0.92, 0.03);
        palette.border = color(0.31, 0.025);
        palette.input = color(0.38, 0.03);
        palette.ring = color(0.72, 0.12);
        palette.sidebar = color(0.14, 0.015);
    } else {
        palette.background = color(0.975, 0.008);
        palette.foreground = color(0.22, 0.02);
        palette.card = color(0.997, 0.003);
        palette.primary = color(0.4, 0.07);
        palette.primary_foreground = color(0.99, 0.005);
        palette.secondary = color(0.935, 0.02);
        palette.secondary_foreground = color(0.27, 0.03);
        palette.muted = color(0.945, 0.012);
        palette.muted_foreground = color(0.47, 0.03);
        palette.accent = color(0.89, 0.04);
        palette.accent_foreground = color(0.28, 0.06);
        palette.border = color(0.88, 0.015);
        palette.input = color(0.82, 0.02);
        palette.ring = color(0.55, 0.14);
        palette.sidebar = color(0.915, 0.018);
    }
    palette.popover = palette.card;
    palette.card_foreground = palette.foreground;
    palette.popover_foreground = palette.foreground;
    palette.sidebar_foreground = palette.foreground;
    palette.sidebar_primary = palette.primary;
    palette.sidebar_primary_foreground = palette.primary_foreground;
    palette.sidebar_accent = palette.card;
    palette.sidebar_accent_foreground = palette.accent_foreground;
    palette.sidebar_border = palette.border;
    palette.sidebar_ring = palette.ring;
    super::generate::fill_control_colors(&mut palette, &super::ColorInput::new());
    palette
}
