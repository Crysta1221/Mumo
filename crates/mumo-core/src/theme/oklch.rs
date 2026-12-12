use super::Color;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
}

impl Oklch {
    pub fn from_color(color: Color) -> Self {
        let [l, a, b] = to_oklab(color);
        Self {
            l,
            c: a.hypot(b),
            h: b.atan2(a).to_degrees().rem_euclid(360.),
        }
    }

    pub fn to_color(self) -> Color {
        let lightness = self.l.clamp(0., 1.);
        let (sin, cos) = self.h.to_radians().sin_cos();
        let at = |chroma| from_oklab([lightness, chroma * cos, chroma * sin]);
        let fits = |rgb: [f64; 3]| rgb.into_iter().all(|v| (-0.0001..=1.0001).contains(&v));
        let rgb = at(self.c);
        if fits(rgb) {
            return Color::from_rgb(rgb);
        }
        // Hold lightness and hue while searching the edge of the sRGB gamut.
        let (mut low, mut high) = (0., self.c);
        for _ in 0..20 {
            let midpoint = (low + high) / 2.;
            if fits(at(midpoint)) {
                low = midpoint;
            } else {
                high = midpoint;
            }
        }
        Color::from_rgb(at(low))
    }
}

fn to_linear(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(value: f64) -> f64 {
    if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1. / 2.4) - 0.055
    }
}

fn to_oklab(color: Color) -> [f64; 3] {
    let [r, g, b] = color.components().map(to_linear);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
    ]
}

fn from_oklab([l, a, b]: [f64; 3]) -> [f64; 3] {
    let m1 = (l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m2 = (l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let m3 = (l - 0.0894841775 * a - 1.291485548 * b).powi(3);
    [
        4.0767416621 * m1 - 3.3077115913 * m2 + 0.2309699292 * m3,
        -1.2684380046 * m1 + 2.6097574011 * m2 - 0.3413193965 * m3,
        -0.0041960863 * m1 - 0.7034186147 * m2 + 1.707614701 * m3,
    ]
    .map(from_linear)
}

pub(super) fn mix(from: Color, to: Color, t: f64) -> Color {
    let a = to_oklab(from);
    let b = to_oklab(to);
    Color::from_rgb(from_oklab(std::array::from_fn(|i| {
        a[i] + (b[i] - a[i]) * t
    })))
}

pub(super) fn shift(color: Color, delta: f64) -> Color {
    let lch = Oklch::from_color(color);
    Oklch {
        l: lch.l + delta,
        ..lch
    }
    .to_color()
}

pub(super) fn composite(color: Color, alpha: f64, under: Color) -> Color {
    let above = color.components();
    let base = under.components();
    Color::from_rgb(std::array::from_fn(|i| {
        above[i] * alpha + base[i] * (1. - alpha)
    }))
}

pub fn luminance(color: Color) -> f64 {
    let [r, g, b] = color.components().map(to_linear);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn contrast_ratio(a: Color, b: Color) -> f64 {
    let a = luminance(a);
    let b = luminance(b);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
