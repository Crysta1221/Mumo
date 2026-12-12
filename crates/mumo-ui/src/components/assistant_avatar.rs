use std::time::{Duration, Instant};

use gpui_kit::{
    App, Bounds, ElementId, Entity, Hsla, InteractiveElement, IntoElement, ParentElement,
    PathBuilder, Pixels, Point, RenderOnce, Styled, Window, canvas, div, point, px, rgb,
};
mod artwork;

use artwork::{Artwork, VIEW_BOX_SIZE};

use crate::motion::{EASE_AVATAR_LOOK, EASE_BLINK_CLOSE, EASE_BLINK_OPEN, EASE_IN_OUT, mix};

const EYE_MORPH_DURATION: Duration = Duration::from_millis(300);
const ERROR_MORPH_DELAY_MS: f32 = 150.0;
const ERROR_SURPRISE_DURATION_MS: f32 = 450.0;
const BLINK_CLOSE_MS: f32 = 85.0;
const BLINK_OPEN_MS: f32 = 125.0;
const BLINK_INTERVAL: Duration = Duration::from_millis(3800);
const THINK_CYCLE_MS: f32 = 5600.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AvatarVariant {
    #[default]
    Ghost,
    Cloud,
    Blob,
    Cat,
    Fox,
    Star,
    Sprout,
    Orb,
}

impl AvatarVariant {
    pub const ALL: [Self; 8] = [
        Self::Ghost,
        Self::Cloud,
        Self::Blob,
        Self::Cat,
        Self::Fox,
        Self::Star,
        Self::Sprout,
        Self::Orb,
    ];

    pub fn from_id(id: &str) -> Self {
        match id {
            "cloud" => Self::Cloud,
            "blob" => Self::Blob,
            "cat" => Self::Cat,
            "fox" => Self::Fox,
            "star" => Self::Star,
            "sprout" => Self::Sprout,
            "orb" => Self::Orb,
            _ => Self::Ghost,
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Ghost => "ghost",
            Self::Cloud => "cloud",
            Self::Blob => "blob",
            Self::Cat => "cat",
            Self::Fox => "fox",
            Self::Star => "star",
            Self::Sprout => "sprout",
            Self::Orb => "orb",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ghost => ui_text!("components.label.label"),
            Self::Cloud => ui_text!("components.label.label_2"),
            Self::Blob => ui_text!("components.label.label_3"),
            Self::Cat => ui_text!("components.label.label_4"),
            Self::Fox => ui_text!("components.label.label_5"),
            Self::Star => ui_text!("components.label.label_6"),
            Self::Sprout => ui_text!("components.label.label_7"),
            Self::Orb => ui_text!("components.label.label_8"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AvatarMood {
    #[default]
    Neutral,
    Thinking,
    Speaking,
    Happy,
    Sad,
}

/// 6-segment closed cubic Bezier contour centered at `(0, 0)` in `64x64` SVG coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
struct EyeShape {
    anchors: [[f32; 2]; 6],
    ctrl_out: [[f32; 2]; 6],
    ctrl_in: [[f32; 2]; 6],
}

impl EyeShape {
    fn lerp(a: &Self, b: &Self, t: f32) -> Self {
        let lerp2 = |u: [f32; 2], v: [f32; 2]| [mix(u[0], v[0], t), mix(u[1], v[1], t)];
        Self {
            anchors: std::array::from_fn(|i| lerp2(a.anchors[i], b.anchors[i])),
            ctrl_out: std::array::from_fn(|i| lerp2(a.ctrl_out[i], b.ctrl_out[i])),
            ctrl_in: std::array::from_fn(|i| lerp2(a.ctrl_in[i], b.ctrl_in[i])),
        }
    }

    fn oval() -> Self {
        // Backup `OVAL_EYE`: M-3.2 0 C-3.2-2.26 -1.77-4.1 0-4.1 C1.77-4.1 3.2-2.26 3.2 0 ...
        Self {
            anchors: [
                [-3.2, 0.0],
                [0.0, -4.1],
                [3.2, 0.0],
                [1.6, 3.55],
                [0.0, 4.1],
                [-1.6, 3.55],
            ],
            ctrl_out: [
                [-3.2, -2.26],
                [1.77, -4.1],
                [3.2, 1.46],
                [1.12, 3.91],
                [-0.56, 4.1],
                [-2.59, 2.82],
            ],
            ctrl_in: [
                [-3.2, 1.46],
                [-1.77, -4.1],
                [3.2, -2.26],
                [2.59, 2.82],
                [0.56, 4.1],
                [-1.12, 3.91],
            ],
        }
    }

    fn dot() -> Self {
        Self {
            anchors: [
                [-3.2, 0.0],
                [0.0, -3.2],
                [3.2, 0.0],
                [1.6, 2.77],
                [0.0, 3.2],
                [-1.6, 2.77],
            ],
            ctrl_out: [
                [-3.2, -1.77],
                [1.77, -3.2],
                [3.2, 1.14],
                [1.12, 3.05],
                [-0.56, 3.2],
                [-2.59, 2.2],
            ],
            ctrl_in: [
                [-3.2, 1.14],
                [-1.77, -3.2],
                [3.2, -1.77],
                [2.59, 2.2],
                [0.56, 3.2],
                [-1.12, 3.05],
            ],
        }
    }

    fn blink() -> Self {
        Self {
            anchors: [
                [-3.5, 0.8],
                [0.0, 0.3],
                [3.5, 0.8],
                [1.8, 1.15],
                [0.0, 1.3],
                [-1.8, 1.15],
            ],
            ctrl_out: [
                [-2.0, 0.45],
                [2.0, 0.3],
                [3.5, 1.0],
                [1.0, 1.25],
                [-1.0, 1.3],
                [-3.2, 0.95],
            ],
            ctrl_in: [
                [-3.5, 1.0],
                [-2.0, 0.3],
                [2.0, 0.45],
                [3.2, 0.95],
                [1.0, 1.3],
                [-1.0, 1.25],
            ],
        }
    }

    fn smiling() -> Self {
        // Backup `SMILING_EYE`:
        // M-4.5 1 C-4.5-1.57 -2.59-3.79 0-3.79 C2.59-3.79 4.5-1.57 4.5 1
        // C4.5 2.68 2.3 2.75 1.84 1.43 C1.47 .43 .79-.32 0-.32
        // C-.79-.32 -1.47 .43 -1.84 1.43 C-2.3 2.75 -4.5 2.68 -4.5 1 Z
        Self {
            anchors: [
                [-4.5, 1.0],
                [0.0, -3.79],
                [4.5, 1.0],
                [1.84, 1.43],
                [0.0, -0.32],
                [-1.84, 1.43],
            ],
            ctrl_out: [
                [-4.5, -1.57],
                [2.59, -3.79],
                [4.5, 2.68],
                [1.47, 0.43],
                [-0.79, -0.32],
                [-2.3, 2.75],
            ],
            ctrl_in: [
                [-4.5, 2.68],
                [-2.59, -3.79],
                [4.5, -1.57],
                [2.3, 2.75],
                [0.79, -0.32],
                [-1.47, 0.43],
            ],
        }
    }

    fn worried(is_left: bool) -> Self {
        if is_left {
            // Backup `WORRIED_EYES[0]`
            Self {
                anchors: [
                    [-4.16, 1.54],
                    [0.0, -2.18],
                    [4.16, -1.54],
                    [2.08, 1.12],
                    [0.0, 2.18],
                    [-2.08, 2.65],
                ],
                ctrl_out: [
                    [-4.16, 0.33],
                    [2.3, -3.03],
                    [4.16, -0.76],
                    [1.46, 1.54],
                    [-0.73, 2.44],
                    [-3.37, 2.74],
                ],
                ctrl_in: [
                    [-4.16, 2.31],
                    [-2.3, -1.33],
                    [4.16, -2.74],
                    [3.37, 0.25],
                    [0.73, 1.91],
                    [-1.46, 2.61],
                ],
            }
        } else {
            // Backup `WORRIED_EYES[1]`
            Self {
                anchors: [
                    [-4.16, -1.54],
                    [0.0, -2.18],
                    [4.16, 1.54],
                    [2.08, 2.65],
                    [0.0, 2.18],
                    [-2.08, 1.12],
                ],
                ctrl_out: [
                    [-4.16, -2.74],
                    [2.3, -1.33],
                    [4.16, 2.31],
                    [1.46, 2.61],
                    [-0.73, 1.91],
                    [-3.37, 0.25],
                ],
                ctrl_in: [
                    [-4.16, -0.76],
                    [-2.3, -3.03],
                    [4.16, 0.33],
                    [3.37, 2.74],
                    [0.73, 2.44],
                    [-1.46, 1.54],
                ],
            }
        }
    }

    fn paint(&self, map: impl Fn([f32; 2]) -> Point<Pixels>, color: Hsla, window: &mut Window) {
        let mut builder = PathBuilder::fill();
        builder.move_to(map(self.anchors[0]));
        for i in 0..6 {
            let next = (i + 1) % 6;
            builder.cubic_bezier_to(
                map(self.anchors[next]),
                map(self.ctrl_out[i]),
                map(self.ctrl_in[next]),
            );
        }
        builder.close();
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
    }
}

fn target_eyes(mood: AvatarMood, round_eyes: bool) -> (EyeShape, EyeShape) {
    match mood {
        AvatarMood::Happy => (EyeShape::smiling(), EyeShape::smiling()),
        AvatarMood::Sad => (EyeShape::worried(true), EyeShape::worried(false)),
        AvatarMood::Neutral | AvatarMood::Thinking | AvatarMood::Speaking => {
            let neutral = if round_eyes {
                EyeShape::dot()
            } else {
                EyeShape::oval()
            };
            (neutral, neutral)
        }
    }
}

fn thinking_gaze(elapsed_ms: f32) -> ([f32; 2], [f32; 2]) {
    let t = (elapsed_ms % THINK_CYCLE_MS) / THINK_CYCLE_MS;
    if t < 0.04 {
        ([0.0, 0.0], [1.0, 1.0])
    } else if t < 0.17 {
        let e = EASE_AVATAR_LOOK.sample((t - 0.04) / 0.13);
        (
            [mix(0.0, 3.5, e), mix(0.0, -1.5, e)],
            [1.0, mix(1.0, 0.94, e)],
        )
    } else if t < 0.26 {
        ([3.5, -1.5], [1.0, 0.94])
    } else if t < 0.43 {
        let e = EASE_AVATAR_LOOK.sample((t - 0.26) / 0.17);
        (
            [mix(3.5, -3.0, e), mix(-1.5, -1.0, e)],
            [1.0, mix(0.94, 0.96, e)],
        )
    } else if t < 0.52 {
        ([-3.0, -1.0], [1.0, 0.96])
    } else if t < 0.66 {
        let e = EASE_AVATAR_LOOK.sample((t - 0.52) / 0.14);
        ([-3.0 * (1.0 - e), -(1.0 - e)], [1.0, mix(0.96, 1.0, e)])
    } else {
        ([0.0, 0.0], [1.0, 1.0])
    }
}

fn error_surprise_pose(morph_elapsed_ms: f32) -> ([f32; 2], [f32; 2]) {
    if morph_elapsed_ms >= ERROR_SURPRISE_DURATION_MS {
        return ([0.0, 0.0], [1.0, 1.0]);
    }
    let t = morph_elapsed_ms / ERROR_SURPRISE_DURATION_MS;
    if t < 0.23 {
        let e = EASE_AVATAR_LOOK.sample(t / 0.23);
        (
            [0.0, mix(0.0, -0.8, e)],
            [mix(1.0, 1.1, e), mix(1.0, 1.22, e)],
        )
    } else if t < (1.0 / 3.0) {
        ([0.0, -0.8], [1.1, 1.22])
    } else {
        let e = EASE_AVATAR_LOOK.sample((t - 1.0 / 3.0) / (2.0 / 3.0));
        (
            [0.0, mix(-0.8, 0.0, e)],
            [mix(1.1, 1.0, e), mix(1.22, 1.0, e)],
        )
    }
}

struct AvatarAnimState {
    started_at: Instant,
    mood: AvatarMood,
    round_eyes: bool,
    from_left: EyeShape,
    from_right: EyeShape,
    morph_started_at: Instant,
    blink_started_at: Option<Instant>,
    timer_armed: bool,
}

/// Animated Mumo assistant avatar matching `backup/src/components/assistant-avatar.tsx`.
#[derive(IntoElement)]
pub struct AssistantAvatar {
    id: ElementId,
    variant: AvatarVariant,
    mood: AvatarMood,
    size_px: f32,
}

pub fn assistant_avatar(
    id: impl Into<ElementId>,
    variant: AvatarVariant,
    mood: AvatarMood,
    size_px: f32,
) -> AssistantAvatar {
    AssistantAvatar {
        id: id.into(),
        variant,
        mood,
        size_px,
    }
}

impl RenderOnce for AssistantAvatar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        let artwork = Artwork::for_variant(self.variant);
        let (init_l, init_r) = target_eyes(self.mood, artwork.round_eyes);

        let state: Entity<AvatarAnimState> = window.use_keyed_state(
            crate::components::keyed_id("mumo-avatar", &self.id),
            cx,
            |_, _| AvatarAnimState {
                started_at: now,
                mood: self.mood,
                round_eyes: artwork.round_eyes,
                from_left: init_l,
                from_right: init_r,
                morph_started_at: now - EYE_MORPH_DURATION - Duration::from_millis(200),
                blink_started_at: None,
                timer_armed: false,
            },
        );

        let view = window.current_view();
        let (left_eye, right_eye, gaze, eye_scale, animate_frame, need_blink_timer) =
            state.update(cx, |s, _| {
                let elapsed_ms = now.saturating_duration_since(s.started_at).as_secs_f32() * 1000.0;
                if s.mood != self.mood || s.round_eyes != artwork.round_eyes {
                    let (prev_l, prev_r) = target_eyes(s.mood, s.round_eyes);
                    let prev_elapsed_ms = now
                        .saturating_duration_since(s.morph_started_at)
                        .as_secs_f32()
                        * 1000.0;
                    let prev_delay = if s.mood == AvatarMood::Sad {
                        ERROR_MORPH_DELAY_MS
                    } else {
                        0.0
                    };
                    let prev_t = ((prev_elapsed_ms - prev_delay)
                        / (EYE_MORPH_DURATION.as_secs_f32() * 1000.0))
                        .clamp(0.0, 1.0);
                    let prev_ease = EASE_IN_OUT.sample(prev_t);
                    s.from_left = EyeShape::lerp(&s.from_left, &prev_l, prev_ease);
                    s.from_right = EyeShape::lerp(&s.from_right, &prev_r, prev_ease);
                    s.mood = self.mood;
                    s.round_eyes = artwork.round_eyes;
                    s.morph_started_at = now;
                }

                let morph_elapsed_ms = now
                    .saturating_duration_since(s.morph_started_at)
                    .as_secs_f32()
                    * 1000.0;
                let delay_ms = if s.mood == AvatarMood::Sad && !reduce_motion {
                    ERROR_MORPH_DELAY_MS
                } else {
                    0.0
                };
                let morph_duration_ms = EYE_MORPH_DURATION.as_secs_f32() * 1000.0;
                let morph_t = if reduce_motion {
                    1.0
                } else {
                    ((morph_elapsed_ms - delay_ms) / morph_duration_ms).clamp(0.0, 1.0)
                };
                let morph_ease = EASE_IN_OUT.sample(morph_t);
                let (tgt_l, tgt_r) = target_eyes(s.mood, s.round_eyes);
                let mut left = EyeShape::lerp(&s.from_left, &tgt_l, morph_ease);
                let mut right = EyeShape::lerp(&s.from_right, &tgt_r, morph_ease);

                let (gaze, eye_scale, expression_active) = if reduce_motion {
                    ([0.0, 0.0], [1.0, 1.0], false)
                } else {
                    match s.mood {
                        AvatarMood::Thinking => {
                            let (g, sc) = thinking_gaze(elapsed_ms);
                            (g, sc, true)
                        }
                        AvatarMood::Speaking => {
                            let pulse = 1.0 + 0.14 * (elapsed_ms * 0.012).sin().abs();
                            ([0.0, 0.0], [1.0, pulse], true)
                        }
                        AvatarMood::Sad => {
                            let (g, sc) = error_surprise_pose(morph_elapsed_ms);
                            (g, sc, morph_elapsed_ms < ERROR_SURPRISE_DURATION_MS + 10.0)
                        }
                        AvatarMood::Neutral | AvatarMood::Happy => ([0.0, 0.0], [1.0, 1.0], false),
                    }
                };

                let mut blinking = false;
                if let Some(blink_start) = s.blink_started_at
                    && !reduce_motion
                    && matches!(s.mood, AvatarMood::Neutral | AvatarMood::Speaking)
                {
                    let blink_ms =
                        now.saturating_duration_since(blink_start).as_secs_f32() * 1000.0;
                    if blink_ms < BLINK_CLOSE_MS {
                        let t = EASE_BLINK_CLOSE.sample(blink_ms / BLINK_CLOSE_MS);
                        left = EyeShape::lerp(&left, &EyeShape::blink(), t);
                        right = EyeShape::lerp(&right, &EyeShape::blink(), t);
                        blinking = true;
                    } else if blink_ms < BLINK_CLOSE_MS + BLINK_OPEN_MS {
                        let t = EASE_BLINK_OPEN.sample((blink_ms - BLINK_CLOSE_MS) / BLINK_OPEN_MS);
                        left = EyeShape::lerp(&EyeShape::blink(), &left, t);
                        right = EyeShape::lerp(&EyeShape::blink(), &right, t);
                        blinking = true;
                    } else {
                        s.blink_started_at = None;
                    }
                }

                let arm = !reduce_motion && matches!(s.mood, AvatarMood::Neutral) && !s.timer_armed;
                if arm {
                    s.timer_armed = true;
                }
                (
                    left,
                    right,
                    gaze,
                    eye_scale,
                    morph_t < 1.0 || blinking || expression_active,
                    arm,
                )
            });

        if need_blink_timer {
            let state_weak = state.downgrade();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(BLINK_INTERVAL).await;
                let changed = state_weak
                    .update(cx, |s, _| {
                        s.timer_armed = false;
                        if matches!(s.mood, AvatarMood::Neutral) {
                            s.blink_started_at = Some(Instant::now());
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if changed {
                    cx.update(|cx| cx.notify(view));
                }
            })
            .detach();
        }
        if animate_frame && !reduce_motion {
            window.request_animation_frame();
        }

        div()
            .id(self.id)
            .w(px(self.size_px))
            .h(px(self.size_px))
            .flex_shrink_0()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        paint_avatar(
                            bounds,
                            artwork,
                            [left_eye, right_eye],
                            gaze,
                            eye_scale,
                            window,
                        );
                    },
                )
                .w_full()
                .h_full(),
            )
    }
}

fn paint_avatar(
    bounds: Bounds<Pixels>,
    artwork: &Artwork,
    eyes: [EyeShape; 2],
    gaze: [f32; 2],
    eye_scale: [f32; 2],
    window: &mut Window,
) {
    let sx = f32::from(bounds.size.width) / VIEW_BOX_SIZE;
    let sy = f32::from(bounds.size.height) / VIEW_BOX_SIZE;
    let origin = bounds.origin;
    let pt = |x: f32, y: f32| point(origin.x + px(x * sx), origin.y + px(y * sy));

    artwork.paint(pt, window);
    let eye_fill = rgb(artwork.eye_color).into();
    for ([center_x, center_y], eye) in artwork.eyes.into_iter().zip(eyes) {
        eye.paint(
            |[x, y]| {
                pt(
                    center_x + gaze[0] + x * eye_scale[0],
                    center_y + gaze[1] + y * eye_scale[1],
                )
            },
            eye_fill,
            window,
        );
    }
}
