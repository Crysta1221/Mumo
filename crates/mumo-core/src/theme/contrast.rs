use super::{Color, Oklch, contrast_ratio};

pub(super) fn min_contrast(color: Color, backgrounds: &[Color]) -> f64 {
    backgrounds
        .iter()
        .map(|&bg| contrast_ratio(color, bg))
        .fold(f64::INFINITY, f64::min)
}

fn away_from(color: Oklch, background: Color) -> f64 {
    if color.l >= Oklch::from_color(background).l {
        1.
    } else {
        -1.
    }
}

pub(super) fn with_contrast(color: Color, backgrounds: &[Color], target: f64) -> Color {
    if min_contrast(color, backgrounds) >= target {
        return color;
    }
    let lch = Oklch::from_color(color);
    let away = away_from(lch, backgrounds[0]);
    for direction in [away, -away] {
        for step in 1..=200 {
            let lightness = lch.l + direction * f64::from(step) * 0.005;
            if !(0. ..=1.).contains(&lightness) {
                break;
            }
            let candidate = Oklch {
                l: lightness,
                ..lch
            }
            .to_color();
            if min_contrast(candidate, backgrounds) >= target {
                return candidate;
            }
        }
    }
    if min_contrast(Color::WHITE, backgrounds) > min_contrast(Color::BLACK, backgrounds) {
        Color::WHITE
    } else {
        Color::BLACK
    }
}

pub(super) fn nudged(color: Color, background: Color, ok: impl Fn(Color) -> bool) -> Color {
    if ok(color) {
        return color;
    }
    let lch = Oklch::from_color(color);
    let away = away_from(lch, background);
    for step in 1..=200 {
        for direction in [away, -away] {
            let l = lch.l + direction * f64::from(step) * 0.005;
            if (0. ..=1.).contains(&l) {
                let candidate = Oklch { l, ..lch }.to_color();
                if ok(candidate) {
                    return candidate;
                }
            }
        }
    }
    color
}
