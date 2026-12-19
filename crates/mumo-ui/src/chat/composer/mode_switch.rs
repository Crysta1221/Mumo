use crate::typography::{TextRole, TextRoleExt};

use super::{
    Composer, ComposerEvent, NARROW_TAB, TAB_COLOR_DURATION, TAB_DURATION, TAB_PADDING,
    TAB_SPACING, mode_icon, mode_label,
};
use crate::{
    assets::icon,
    components::with_tooltip_shortcut,
    motion::{
        EASE, EASE_SPRING, PresenceState, PresenceTiming, Transition, hover_bg, mix_color_oklch,
    },
};
use gpui_kit::{
    Context, FontWeight, Hsla, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    SharedString, Styled, TextRun, Window, div, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{
    storage::Mode,
    theme::{Oklch, mode_palette},
};
use std::time::{Duration, Instant};

impl Composer {
    pub(super) fn tabs(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let duration = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            TAB_DURATION
        };
        let color_duration = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            TAB_COLOR_DURATION
        };
        let now = Instant::now();
        let mode = self.display.mode;
        let style = window.text_style();
        let mut font = style.font();
        font.weight = FontWeight::SEMIBOLD;
        let label: SharedString = mode_label(mode).into();
        let run = TextRun {
            len: label.len(),
            font,
            color: style.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        // Match the label's measured advance, including the Japanese fallback's kana spacing.
        let label_width = window
            .text_system()
            .shape_line(label, px(TextRole::Secondary.size()), &[run], None)
            .width;
        let target = tab_layout(mode, f32::from(label_width).round());
        let layout = window.use_keyed_state("mode-tab-layout", cx, |_, _| Transition::new(target));
        let ([left, width, first, second, third], moving) = layout.update(cx, |layout, _| {
            layout.retarget(target, now, duration, EASE_SPRING);
            layout.sample(now, duration, EASE_SPRING)
        });
        let ([lightness, a, b], changing) = self.tab_color.sample(now, color_duration, EASE);
        if moving || changing {
            window.request_animation_frame();
        }
        let accent = Oklch {
            l: f64::from(lightness),
            c: f64::from(a.hypot(b)),
            h: f64::from(b.atan2(a).to_degrees().rem_euclid(360.0)),
        }
        .to_color();
        let palette = &self.display.palette;
        let hover = hover_bg(palette);
        let fg: Hsla = rgb(palette.foreground.rgb()).into();
        let reduce_motion = cx.reduce_motion();
        let tab_focus = window.use_keyed_state("mode-tab-focus", cx, |_, cx| {
            Mode::ALL.map(|_| cx.focus_handle())
        });
        let tab_focus = tab_focus.read(cx).clone();
        let target_focus = tab_focus.clone();
        let visuals = window.use_keyed_state("mode-tab-visuals", cx, |_, _| {
            Mode::ALL.map(|item| [PresenceState::new(item == mode); 2])
        });
        let visuals = visuals.update(cx, |visuals, _| {
            Mode::ALL.map(|item| {
                let [label, tint] = &mut visuals[item as usize];
                let (opacity, fading_label) = label.sample_open(
                    item == mode,
                    now,
                    (
                        PresenceTiming::new(200, EASE).delay(100),
                        PresenceTiming::new(200, EASE),
                    ),
                    reduce_motion,
                );
                let color_timing = PresenceTiming::new(250, EASE);
                let (color, changing_tint) = tint.sample_open(
                    item == mode,
                    now,
                    (color_timing, color_timing),
                    reduce_motion,
                );
                if fading_label || changing_tint {
                    window.request_animation_frame();
                }
                (opacity, color)
            })
        });

        div()
            .id("mode-switch-group")
            .relative()
            .flex()
            .items_center()
            .p(px(TAB_PADDING))
            .gap(px(TAB_SPACING))
            .flex_shrink_0()
            .rounded_full()
            .bg(rgb(palette.muted.rgb()))
            .on_key_down(cx.listener(move |this, key: &KeyDownEvent, window, cx| {
                if key.keystroke.modifiers.control || key.keystroke.modifiers.alt {
                    return;
                }
                let next = match key.keystroke.key.as_str() {
                    "right" | "down" => match this.display.mode {
                        Mode::Translate => Some(Mode::Talk),
                        Mode::Talk => Some(Mode::Learn),
                        Mode::Learn => Some(Mode::Translate),
                    },
                    "left" | "up" => match this.display.mode {
                        Mode::Translate => Some(Mode::Learn),
                        Mode::Talk => Some(Mode::Translate),
                        Mode::Learn => Some(Mode::Talk),
                    },
                    "home" => Some(Mode::Translate),
                    "end" => Some(Mode::Learn),
                    _ => None,
                };
                if let Some(next_mode) = next {
                    cx.emit(ComposerEvent::Switch(next_mode));
                    target_focus[next_mode as usize].focus(window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .absolute()
                    .top(px(TAB_PADDING))
                    .left(px(left))
                    .w(px(width))
                    .h(px(32.))
                    .rounded_full()
                    .bg(rgb(accent.rgb())),
            )
            .children(
                Mode::ALL
                    .into_iter()
                    .zip([first, second, third])
                    .map(|(item, span)| {
                        let selected = item == mode;
                        let (label_opacity, tint) = visuals[item as usize];
                        let text_color = mix_color_oklch(
                            palette.muted_foreground,
                            mode_palette(item, self.display.scheme).primary_foreground,
                            tint,
                        );
                        let keys: &'static [&'static str] = match item {
                            Mode::Translate => &["Ctrl", "1"],
                            Mode::Talk => &["Ctrl", "2"],
                            Mode::Learn => &["Ctrl", "3"],
                        };
                        let tip_id = SharedString::from(format!("mode-tab-tip-{}", item.id()));
                        let btn = gpui_kit::base::Button::new(item.id())
                            .flex()
                            .items_center()
                            .justify_start()
                            .px(px(8.))
                            .gap(px(6.))
                            .w(px(span))
                            .h(px(32.))
                            .overflow_hidden()
                            .rounded_full()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .text_role(TextRole::Secondary)
                            .font_weight(FontWeight::SEMIBOLD)
                            .accessibility_label(mode_label(item))
                            .track_focus(&tab_focus[item as usize])
                            .tab_stop(selected)
                            .text_color(rgb(text_color.rgb()))
                            .when(!selected, |b| b.hover(move |s| s.bg(hover).text_color(fg)))
                            .child(icon(mode_icon(item), 18.))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .opacity(label_opacity)
                                    .child(mode_label(item)),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.emit(ComposerEvent::Switch(item));
                                this.focus(window, cx);
                                cx.stop_propagation();
                            }));
                        with_tooltip_shortcut(btn, tip_id, mode_label(item), keys, palette)
                    }),
            )
    }
}

fn tab_layout(mode: Mode, label_width: f32) -> [f32; 5] {
    let i = mode as usize;
    let width = 44.0 + label_width;
    let widths: [f32; 3] = std::array::from_fn(|index| if i == index { width } else { NARROW_TAB });
    [
        TAB_PADDING + i as f32 * (NARROW_TAB + TAB_SPACING),
        width,
        widths[0],
        widths[1],
        widths[2],
    ]
}

pub(super) fn lab_color(color: mumo_core::theme::Color) -> [f32; 3] {
    let Oklch { l, c, h } = Oklch::from_color(color);
    let (sin, cos) = h.to_radians().sin_cos();
    [l as f32, (c * cos) as f32, (c * sin) as f32]
}
