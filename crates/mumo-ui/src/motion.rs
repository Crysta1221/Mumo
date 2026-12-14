use std::time::{Duration, Instant};

use gpui_kit::{App, Hsla, Window, rgb};
use mumo_core::theme::{Color, Oklch, StatusColor, StatusColors, ThemePalette};

#[derive(Clone, Copy)]
pub struct Easing(pub f32, pub f32, pub f32, pub f32);

pub const EASE_SETTLE: Easing = Easing(0.2, 0.9, 0.3, 1.0);
pub const EASE: Easing = Easing(0.25, 0.1, 0.25, 1.0);
pub const EASE_OUT: Easing = Easing(0.0, 0.0, 0.58, 1.0);
pub const EASE_IN_OUT: Easing = Easing(0.42, 0.0, 0.58, 1.0);
pub const EASE_SPRING: Easing = Easing(0.3, 1.25, 0.4, 1.0);
pub const EASE_ROTATING_BOUNCE: Easing = Easing(0.34, 1.32, 0.64, 1.0);
pub const EASE_SWAP_ROTATE: Easing = Easing(0.2, 0.9, 0.3, 1.2);
pub const EASE_AVATAR_LOOK: Easing = Easing(0.37, 0.0, 0.63, 1.0);
pub const EASE_BLINK_CLOSE: Easing = Easing(0.55, 0.0, 0.87, 0.5);
pub const EASE_BLINK_OPEN: Easing = Easing(0.19, 0.8, 0.4, 1.0);

impl Easing {
    pub fn sample(self, time: f32) -> f32 {
        if time <= 0.0 || time >= 1.0 {
            return time.clamp(0.0, 1.0);
        }
        let mut low = 0.0;
        let mut high = 1.0;
        for _ in 0..16 {
            let middle = (low + high) * 0.5;
            if cubic(self.0, self.2, middle) < time {
                low = middle;
            } else {
                high = middle;
            }
        }
        cubic(self.1, self.3, (low + high) * 0.5)
    }
}

fn cubic(first: f32, second: f32, t: f32) -> f32 {
    let tail = 1.0 - t;
    3.0 * tail * tail * t * first + 3.0 * tail * t * t * second + t * t * t
}

pub fn mix(from: f32, to: f32, factor: f32) -> f32 {
    from + (to - from) * factor
}

pub fn entrance(
    started_at: Option<Instant>,
    now: Instant,
    delay: Duration,
    duration: Duration,
    easing: Easing,
    window: &Window,
    cx: &App,
) -> f32 {
    if !cx.reduce_motion()
        && let Some(start) = started_at
    {
        let elapsed = now.saturating_duration_since(start);
        if elapsed < delay + duration {
            window.request_animation_frame();
            let t = elapsed.saturating_sub(delay).as_secs_f32() / duration.as_secs_f32();
            return easing.sample(t);
        }
    }
    1.0
}

pub struct Transition<const N: usize> {
    from: [f32; N],
    to: [f32; N],
    start: Instant,
}

impl<const N: usize> Transition<N> {
    pub fn new(value: [f32; N]) -> Self {
        Self {
            from: value,
            to: value,
            start: Instant::now(),
        }
    }

    pub fn retarget(
        &mut self,
        target: [f32; N],
        now: Instant,
        duration: Duration,
        easing: Easing,
    ) -> bool {
        if self.to == target {
            return false;
        }
        self.from = self.sample(now, duration, easing).0;
        self.to = target;
        self.start = now;
        true
    }

    pub fn sample(&self, now: Instant, duration: Duration, easing: Easing) -> ([f32; N], bool) {
        let elapsed = now.saturating_duration_since(self.start);
        if self.from == self.to || elapsed >= duration {
            return (self.to, false);
        }
        let progress = easing.sample(elapsed.as_secs_f32() / duration.as_secs_f32());
        (
            std::array::from_fn(|i| mix(self.from[i], self.to[i], progress)),
            true,
        )
    }
}

#[inline]
pub fn rgba_alpha(color: Color, alpha: f32) -> Hsla {
    Hsla {
        a: alpha.clamp(0.0, 1.0),
        ..rgb(color.rgb()).into()
    }
}

#[inline]
pub fn hover_bg(palette: &ThemePalette) -> Hsla {
    rgba_alpha(palette.foreground, palette.hover_alpha)
}

#[inline]
pub fn hover_strong_bg(palette: &ThemePalette) -> Hsla {
    rgba_alpha(palette.foreground, palette.hover_strong_alpha)
}

pub fn mix_color_oklch(from: Color, to: Color, factor: f32) -> Color {
    let t = f64::from(factor.clamp(0.0, 1.0));
    if t <= 0.0 {
        return from;
    }
    if t >= 1.0 {
        return to;
    }
    let a = Oklch::from_color(from);
    let b = Oklch::from_color(to);
    let hue = if a.c < 0.002 {
        b.h
    } else if b.c < 0.002 {
        a.h
    } else {
        let mut delta = (b.h - a.h).rem_euclid(360.0);
        if delta > 180.0 {
            delta -= 360.0;
        }
        (a.h + delta * t).rem_euclid(360.0)
    };
    Oklch {
        l: a.l + (b.l - a.l) * t,
        c: a.c + (b.c - a.c) * t,
        h: hue,
    }
    .to_color()
}

pub fn mix_palette(from: &ThemePalette, to: &ThemePalette, factor: f32) -> ThemePalette {
    let t = factor.clamp(0.0, 1.0);
    if t <= 0.0 {
        return *from;
    }
    if t >= 1.0 {
        return *to;
    }
    let c = |a, b| mix_color_oklch(a, b, t);
    let s = |a: StatusColor, b: StatusColor| StatusColor {
        color: c(a.color, b.color),
        background_alpha: mix(a.background_alpha, b.background_alpha, t),
    };
    ThemePalette {
        background: c(from.background, to.background),
        foreground: c(from.foreground, to.foreground),
        content: c(from.content, to.content),
        card: c(from.card, to.card),
        card_foreground: c(from.card_foreground, to.card_foreground),
        popover: c(from.popover, to.popover),
        popover_foreground: c(from.popover_foreground, to.popover_foreground),
        primary: c(from.primary, to.primary),
        primary_foreground: c(from.primary_foreground, to.primary_foreground),
        primary_hover: c(from.primary_hover, to.primary_hover),
        secondary: c(from.secondary, to.secondary),
        secondary_foreground: c(from.secondary_foreground, to.secondary_foreground),
        secondary_hover: c(from.secondary_hover, to.secondary_hover),
        muted: c(from.muted, to.muted),
        muted_foreground: c(from.muted_foreground, to.muted_foreground),
        accent: c(from.accent, to.accent),
        accent_foreground: c(from.accent_foreground, to.accent_foreground),
        destructive: c(from.destructive, to.destructive),
        border: c(from.border, to.border),
        input: c(from.input, to.input),
        input_background: c(from.input_background, to.input_background),
        ring: c(from.ring, to.ring),
        sidebar: c(from.sidebar, to.sidebar),
        sidebar_foreground: c(from.sidebar_foreground, to.sidebar_foreground),
        sidebar_primary: c(from.sidebar_primary, to.sidebar_primary),
        sidebar_primary_foreground: c(
            from.sidebar_primary_foreground,
            to.sidebar_primary_foreground,
        ),
        sidebar_accent: c(from.sidebar_accent, to.sidebar_accent),
        sidebar_accent_foreground: c(from.sidebar_accent_foreground, to.sidebar_accent_foreground),
        sidebar_border: c(from.sidebar_border, to.sidebar_border),
        sidebar_ring: c(from.sidebar_ring, to.sidebar_ring),
        chart: std::array::from_fn(|i| c(from.chart[i], to.chart[i])),
        status: StatusColors {
            good: s(from.status.good, to.status.good),
            info: s(from.status.info, to.status.info),
            important: s(from.status.important, to.status.important),
            warn: s(from.status.warn, to.status.warn),
            bad: s(from.status.bad, to.status.bad),
        },
        hover_alpha: mix(from.hover_alpha, to.hover_alpha, t),
        hover_strong_alpha: mix(from.hover_strong_alpha, to.hover_strong_alpha, t),
    }
}

#[derive(Clone, Copy)]
pub struct PresenceTiming {
    duration: Duration,
    delay: Duration,
    easing: Easing,
}

impl PresenceTiming {
    pub const fn new(ms: u64, easing: Easing) -> Self {
        Self {
            duration: Duration::from_millis(ms),
            delay: Duration::ZERO,
            easing,
        }
    }

    pub const fn delay(mut self, ms: u64) -> Self {
        self.delay = Duration::from_millis(ms);
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PresencePhase {
    #[default]
    Hidden,
    Entering,
    Open,
    Exiting,
}

#[derive(Clone, Copy, Debug)]
pub struct PresenceState {
    phase: PresencePhase,
    started_at: Instant,
    progress_at_turn: f32,
}

impl Default for PresenceState {
    fn default() -> Self {
        Self::new(false)
    }
}

impl PresenceState {
    pub fn new(open: bool) -> Self {
        Self {
            phase: if open {
                PresencePhase::Open
            } else {
                PresencePhase::Hidden
            },
            started_at: Instant::now(),
            progress_at_turn: if open { 1.0 } else { 0.0 },
        }
    }

    pub fn sample_open(
        &mut self,
        open: bool,
        now: Instant,
        (enter, exit): (PresenceTiming, PresenceTiming),
        reduce_motion: bool,
    ) -> (f32, bool) {
        if reduce_motion {
            *self = Self::new(open);
            return (self.progress_at_turn, false);
        }
        let (current, _) = self.fraction(now, enter, exit);
        if open != matches!(self.phase, PresencePhase::Open | PresencePhase::Entering) {
            self.progress_at_turn = current;
            self.phase = if open {
                PresencePhase::Entering
            } else {
                PresencePhase::Exiting
            };
            self.started_at = now;
        }
        self.fraction(now, enter, exit)
    }

    pub fn is_mounted(&self) -> bool {
        self.phase != PresencePhase::Hidden
    }

    fn fraction(
        &mut self,
        now: Instant,
        enter: PresenceTiming,
        exit: PresenceTiming,
    ) -> (f32, bool) {
        let (target, timing, done) = match self.phase {
            PresencePhase::Hidden => return (0.0, false),
            PresencePhase::Open => return (1.0, false),
            PresencePhase::Entering => (1.0, enter, PresencePhase::Open),
            PresencePhase::Exiting => (0.0, exit, PresencePhase::Hidden),
        };
        let start = self.progress_at_turn;
        let total = timing.duration.mul_f32((target - start).abs());
        let elapsed = now.saturating_duration_since(self.started_at);
        let delay = if start == 0.0 && target == 1.0 {
            timing.delay
        } else {
            Duration::ZERO
        };
        if total.is_zero() || elapsed >= delay + total {
            self.phase = done;
            return (target, false);
        }
        let linear = elapsed.saturating_sub(delay).as_secs_f32() / total.as_secs_f32();
        (mix(start, target, timing.easing.sample(linear)), true)
    }
}

#[cfg(test)]
mod tests;
