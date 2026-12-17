mod content;

use crate::typography::TextRole;
pub use content::Headline;
use content::{LANGUAGE_POOLS, static_headline_for_locale};

use std::time::{Duration, Instant};

use gpui_kit::{
    App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, canvas, div, img, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{storage::Mode, theme::ThemePalette};
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    assets::flag_image,
    motion::{EASE_OUT, EASE_ROTATING_BOUNCE, EASE_SETTLE, Transition, mix},
};

const CYCLE_DURATION: Duration = Duration::from_millis(3500);
const STAGGER_MS: f32 = 30.0;
const BOUNCE_MS: f32 = 650.0;
const FLAG_ENTER_MS: f32 = 500.0;
const WIDTH_EASE_DURATION: Duration = Duration::from_millis(500);
const SESSION_COUNT: usize = 14;
const LINE_HEIGHT: f32 = 39.0;
const REEL_GUTTER: f32 = 8.0;

struct RotatingState {
    draw: Vec<Headline>,
    step_started_at: Instant,
    step: usize,
    tick: usize,
    measured_word_width: Option<f32>,
    width_anim: Transition<1>,
}

impl RotatingState {
    fn new(now: Instant) -> Self {
        let mut seed = now
            .elapsed()
            .as_nanos()
            .wrapping_add(std::process::id() as u128) as u64;
        if seed == 0 {
            seed = 0x9e37_79b9_7f4a_7c15;
        }
        let next_rand = |s: &mut u64| -> usize {
            *s ^= *s << 13;
            *s ^= *s >> 7;
            *s ^= *s << 17;
            *s as usize
        };
        let mut pool: Vec<usize> = (0..LANGUAGE_POOLS.len()).collect();
        for i in (1..pool.len()).rev() {
            let j = next_rand(&mut seed) % (i + 1);
            pool.swap(i, j);
        }
        pool.truncate(SESSION_COUNT);
        let draw: Vec<Headline> = pool
            .into_iter()
            .map(|lang_idx| {
                let entry = LANGUAGE_POOLS[lang_idx];
                let line_idx = next_rand(&mut seed) % entry.lines.len();
                Headline {
                    text: entry.lines[line_idx],
                    flag: entry.flag,
                }
            })
            .collect();
        Self {
            draw,
            step_started_at: now,
            step: 0,
            tick: 0,
            measured_word_width: None,
            width_anim: Transition::new([220.0]),
        }
    }
}

/// Empty-state headline with optional rotating multi-language transitions.
#[derive(IntoElement)]
pub struct EmptyHeadline {
    id: ElementId,
    palette: ThemePalette,
    animate: bool,
}

impl EmptyHeadline {
    pub fn animate(mut self, animate: bool) -> Self {
        self.animate = animate;
        self
    }
}

pub fn empty_headline(
    id: impl Into<ElementId>,
    _mode: Mode,
    palette: &ThemePalette,
) -> EmptyHeadline {
    EmptyHeadline {
        id: id.into(),
        palette: *palette,
        animate: true,
    }
}

impl RenderOnce for EmptyHeadline {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if !self.animate {
            let headline = static_headline_for_locale(crate::i18n::current_locale_id());
            let flag = flag_image(headline.flag, 52);
            return div()
                .id(self.id)
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .pb(px(12.))
                .h(px(LINE_HEIGHT + 12.))
                .when_some(flag, |row, image| {
                    row.child(
                        img(image)
                            .w(px(26.))
                            .h(px(26.))
                            .rounded_full()
                            .flex_shrink_0(),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(LINE_HEIGHT + 2. * REEL_GUTTER))
                        .whitespace_nowrap()
                        .text_size(px(TextRole::HeroHeading.size()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(LINE_HEIGHT))
                        .text_color(rgb(self.palette.foreground.rgb()))
                        .child(SharedString::from(headline.text)),
                )
                .into_any_element();
        }

        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        let state = window.use_keyed_state(
            crate::components::keyed_id("mumo-rotating-headline", &self.id),
            cx,
            |_, _| RotatingState::new(now),
        );

        let (headline, previous, elapsed_ms, anim_width, width_running) =
            state.update(cx, |s, _| {
                if !reduce_motion
                    && now.saturating_duration_since(s.step_started_at) >= CYCLE_DURATION
                {
                    let steps = (now.saturating_duration_since(s.step_started_at).as_millis()
                        / CYCLE_DURATION.as_millis()) as usize;
                    s.step = (s.step + steps) % s.draw.len();
                    s.tick = s.tick.saturating_add(steps);
                    s.step_started_at = now;
                }
                let current = s.draw[s.step];
                let prev = if s.tick > 0 {
                    let prev_idx = (s.step + s.draw.len() - 1) % s.draw.len();
                    Some(s.draw[prev_idx])
                } else {
                    None
                };
                let ms = now
                    .saturating_duration_since(s.step_started_at)
                    .as_secs_f32()
                    * 1000.0;
                let (w, w_running) = if s.measured_word_width.is_some() {
                    if reduce_motion {
                        (s.measured_word_width, false)
                    } else {
                        let (vals, running) =
                            s.width_anim.sample(now, WIDTH_EASE_DURATION, EASE_OUT);
                        (Some(vals[0]), running)
                    }
                } else {
                    (None, false)
                };
                (current, prev, ms, w, w_running)
            });

        let in_graphemes = animation_parts(headline, reduce_motion);
        let out_graphemes = previous
            .map(|headline| animation_parts(headline, reduce_motion))
            .unwrap_or_default();

        let in_end_ms = in_graphemes.len() as f32 * STAGGER_MS + BOUNCE_MS;
        let out_end_ms = out_graphemes.len() as f32 * STAGGER_MS + BOUNCE_MS;
        let anim_end_ms = in_end_ms.max(out_end_ms).max(FLAG_ENTER_MS);

        let view = window.current_view();
        let timer_state = window.use_keyed_state(
            crate::components::keyed_id("mumo-headline-timer", &self.id),
            cx,
            |_, _| false,
        );
        let should_arm = !reduce_motion
            && timer_state.update(cx, |armed, _| {
                if !*armed {
                    *armed = true;
                    true
                } else {
                    false
                }
            });
        if should_arm {
            let state_weak = timer_state.downgrade();
            let remaining = CYCLE_DURATION
                .saturating_sub(now.saturating_duration_since(state.read(cx).step_started_at))
                .max(Duration::from_millis(50));
            cx.spawn(async move |cx| {
                cx.background_executor().timer(remaining).await;
                let _ = state_weak.update(cx, |armed, _| {
                    *armed = false;
                });
                cx.update(|cx| cx.notify(view));
            })
            .detach();
        }
        if !reduce_motion && (elapsed_ms < anim_end_ms || width_running) {
            window.request_animation_frame();
        }

        let flag = flag_image(headline.flag, 52);
        let flag_progress = if reduce_motion {
            1.0
        } else {
            EASE_SETTLE.sample((elapsed_ms / FLAG_ENTER_MS).clamp(0.0, 1.0))
        };

        let width_tracker = state.clone();
        let incoming_word = div()
            .flex()
            .flex_shrink_0()
            .items_baseline()
            .whitespace_nowrap()
            .children(in_graphemes.into_iter().enumerate().map(|(i, token)| {
                let (opacity, offset_y) = if reduce_motion {
                    (1.0, 0.0)
                } else {
                    let local = ((elapsed_ms - i as f32 * STAGGER_MS) / BOUNCE_MS).clamp(0.0, 1.0);
                    let ease = EASE_ROTATING_BOUNCE.sample(local);
                    let op = if local <= 0.0 {
                        0.0
                    } else {
                        (local / 0.15).clamp(0.0, 1.0)
                    };
                    (op, mix(LINE_HEIGHT, 0.0, ease))
                };
                div()
                    .relative()
                    .top(px(offset_y))
                    .opacity(opacity)
                    .child(SharedString::from(token))
            }))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let w = f32::from(bounds.size.width);
                        if w > 1.0 {
                            let need_frame = width_tracker.update(cx, |s, _| {
                                let changed = s
                                    .measured_word_width
                                    .is_none_or(|prev| (prev - w).abs() > 0.5);
                                if s.measured_word_width.is_none() {
                                    s.measured_word_width = Some(w);
                                    s.width_anim = Transition::new([w]);
                                    true
                                } else if changed {
                                    s.measured_word_width = Some(w);
                                    s.width_anim.retarget(
                                        [w],
                                        Instant::now(),
                                        WIDTH_EASE_DURATION,
                                        EASE_OUT,
                                    );
                                    true
                                } else {
                                    false
                                }
                            });
                            if need_frame {
                                window.request_animation_frame();
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );

        let outgoing_word =
            if !reduce_motion && !out_graphemes.is_empty() && elapsed_ms < out_end_ms {
                Some(
                    div()
                        .absolute()
                        .top(px(REEL_GUTTER))
                        .left_0()
                        .flex()
                        .items_baseline()
                        .whitespace_nowrap()
                        .children(out_graphemes.into_iter().enumerate().map(|(i, token)| {
                            let local =
                                ((elapsed_ms - i as f32 * STAGGER_MS) / BOUNCE_MS).clamp(0.0, 1.0);
                            let ease = EASE_ROTATING_BOUNCE.sample(local);
                            let op = if local < 0.85 {
                                1.0
                            } else {
                                (1.0 - (local - 0.85) / 0.15).clamp(0.0, 1.0)
                            };
                            let y = mix(0.0, -LINE_HEIGHT, ease);
                            div()
                                .relative()
                                .top(px(y))
                                .opacity(op)
                                .child(SharedString::from(token))
                        })),
                )
            } else {
                None
            };

        div()
            .id(self.id)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .pb(px(12.))
            .h(px(LINE_HEIGHT + 12.))
            .when_some(flag, |row, image| {
                row.child(
                    div()
                        .relative()
                        .top(px(mix(12.0, 0.0, flag_progress)))
                        .opacity(flag_progress.clamp(0.0, 1.0))
                        .child(
                            img(image)
                                .w(px(26.))
                                .h(px(26.))
                                .rounded_full()
                                .flex_shrink_0(),
                        ),
                )
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .h(px(LINE_HEIGHT + 2. * REEL_GUTTER))
                    .overflow_hidden()
                    .when_some(anim_width, |box_el, w| box_el.w(px(w)))
                    .text_size(px(TextRole::HeroHeading.size()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(px(LINE_HEIGHT))
                    .text_color(rgb(self.palette.foreground.rgb()))
                    .child(incoming_word)
                    .when_some(outgoing_word, |box_el, out| box_el.child(out)),
            )
            .into_any_element()
    }
}

// Shape these headlines together so joining scripts and bidirectional text keep their letter order.
fn animation_parts(headline: Headline, reduce_motion: bool) -> Vec<&'static str> {
    if reduce_motion || matches!(headline.flag, "sa" | "ir" | "il" | "in" | "th") {
        vec![headline.text]
    } else {
        headline.text.graphemes(true).collect()
    }
}
