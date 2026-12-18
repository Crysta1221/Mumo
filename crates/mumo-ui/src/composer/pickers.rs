use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};

use super::{Choice, Composer, PickerKind, SWAP_ROTATE_DURATION};
use crate::{
    assets::{PhosphorIcon as I, color_logo_image, flag_image, icon, mono_logo_svg, rotating_svg},
    components::{PopoverLeading, list_popover, with_tooltip},
    motion::{
        EASE_SWAP_ROTATE, Easing, PresenceState, PresenceTiming, hover_bg, hover_strong_bg,
        mix_color_oklch, rgba_alpha,
    },
};
use gpui_kit::{
    Anchor, AnyElement, App, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, Styled, Window, canvas, div, img, prelude::FluentBuilder as _, px,
    rgb,
};
use mumo_core::{
    storage::Mode,
    theme::{ColorScheme, ThemePalette},
};
use std::{
    f32::consts::PI,
    time::{Duration, Instant},
};

impl Composer {
    pub(super) fn picker(&self, kind: PickerKind, cx: &Context<Self>) -> AnyElement {
        let i = kind as usize;
        let palette = self.display.palette;
        let choices = &self.display.choices[i];
        let label = self.display.labels[i].clone();
        let selected_id = self.display.selected_ids[i].clone();
        let matched = selected_id
            .as_deref()
            .and_then(|sid| choices.iter().find(|c| c.id == sid))
            .or_else(|| choices.iter().find(|c| c.label == label || c.id == label))
            .cloned();

        let disabled_reason = match kind {
            PickerKind::Style => self.display.style_disabled_reason.clone(),
            PickerKind::Model => None,
            _ if choices.is_empty() => Some(ui_fmt!("composer.picker.select", kind.title())),
            _ => None,
        };

        if let Some(reason) = disabled_reason {
            let btn = self.picker_button(kind, &label, matched.as_ref(), false, true);
            return with_tooltip(
                div().id(("picker-disabled", i)).child(btn),
                ("picker-disabled-tip", i),
                reason,
                &palette,
            )
            .into_any_element();
        }

        let picker_entity = self.pickers[i].clone();
        let anchor = if kind == PickerKind::Model {
            Anchor::BottomRight
        } else {
            Anchor::BottomLeft
        };
        let label_for_trigger = label.clone();
        let matched_for_trigger = matched;
        let mode = self.display.mode;
        let scheme = self.display.scheme;
        let narrow = self.narrow;
        let model_ready = self.display.model_ready;
        let trigger_tooltip = if kind == PickerKind::Model {
            self.display.model_tooltip.clone().filter(|_| model_ready)
        } else {
            Some(label.clone())
        };
        let weak_self = cx.weak_entity();
        let track_pair =
            matches!(kind, PickerKind::Source | PickerKind::Target) && mode != Mode::Learn;

        list_popover(
            ("composer-picker", i),
            &picker_entity,
            anchor,
            move |open, focus| {
                let mut btn = render_picker_button(PickerButtonProps {
                    kind,
                    label: &label_for_trigger,
                    choice: matched_for_trigger.as_ref(),
                    open,
                    disabled: false,
                    narrow,
                    mode,
                    scheme,
                    model_ready,
                    palette: &palette,
                })
                .popover_trigger(open, focus);
                if track_pair {
                    let weak = weak_self.clone();
                    btn = btn.child(
                        canvas(
                            move |bounds, window, cx| {
                                let w = f32::from(bounds.size.width);
                                if w > 1.0 {
                                    let _ = weak.update(cx, |this, _| {
                                        let slot = if kind == PickerKind::Source {
                                            &mut this.pair_src_w
                                        } else {
                                            &mut this.pair_tgt_w
                                        };
                                        if w > *slot + 0.5 {
                                            *slot = w;
                                            window.request_animation_frame();
                                        }
                                    });
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    );
                }
                if !open && let Some(tip) = trigger_tooltip {
                    with_tooltip(btn, ("picker-tip", i), tip, &palette).into_any_element()
                } else {
                    btn.into_any_element()
                }
            },
        )
        .into_any_element()
    }

    fn picker_button(
        &self,
        kind: PickerKind,
        label: &str,
        choice: Option<&Choice>,
        open: bool,
        disabled: bool,
    ) -> gpui_kit::base::Button {
        render_picker_button(PickerButtonProps {
            kind,
            label,
            choice,
            open,
            disabled,
            narrow: self.narrow,
            mode: self.display.mode,
            scheme: self.display.scheme,
            model_ready: self.display.model_ready,
            palette: &self.display.palette,
        })
    }

    pub(super) fn sheet_bar(&self, window: &Window, cx: &Context<Self>) -> Div {
        let palette = &self.display.palette;
        let is_learn = self.display.mode == Mode::Learn;
        let h_pad = if self.narrow { 10.0 } else { 20.0 };

        let content: AnyElement = if is_learn {
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .min_w_0()
                        .max_w(px(176.))
                        .child(self.picker(PickerKind::Target, cx)),
                )
                .child(
                    div()
                        .mx(px(if self.narrow { 2. } else { 6. }))
                        .w(px(1.))
                        .h(px(20.))
                        .flex_shrink_0()
                        .bg(rgb(palette.border.rgb())),
                )
                .child(
                    div()
                        .min_w_0()
                        .child(self.picker(PickerKind::LearnKind, cx)),
                )
                .child(
                    div()
                        .min_w_0()
                        .child(self.picker(PickerKind::LearnLevel, cx)),
                )
                .into_any_element()
        } else {
            let now = Instant::now();
            let reduce = cx.reduce_motion();
            let ([angle_rad], rotating) = self.swap_angle.sample(
                now,
                if reduce {
                    Duration::ZERO
                } else {
                    SWAP_ROTATE_DURATION
                },
                EASE_SWAP_ROTATE,
            );
            if rotating && !reduce {
                window.request_animation_frame();
            }
            let swap_color = if self.display.can_swap {
                rgb(palette.muted_foreground.rgb()).into()
            } else {
                rgba_alpha(palette.muted_foreground, 0.50)
            };
            let swap_tip = if self.display.can_swap {
                ui_text!("composer.languages.swap").to_owned()
            } else {
                let src_label = if self.display.mode == Mode::Translate {
                    ui_text!("composer.languages.source")
                } else {
                    ui_text!("composer.languages.input")
                };
                ui_fmt!(
                    "composer.languages.auto_swap_unavailable",
                    src_label = src_label
                )
            };
            let hover = hover_bg(palette);
            let fg: Hsla = rgb(palette.foreground.rgb()).into();
            let swap_btn = gpui_kit::base::Button::new("swap-languages")
                .w(px(32.))
                .h(px(32.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .disabled(!self.display.can_swap)
                .accessibility_label(ui_text!("composer.languages.swap"))
                .when(!self.display.can_swap, |b| b.opacity(0.50))
                .when(self.display.can_swap, |b| {
                    b.cursor_pointer()
                        .hover(move |s| s.bg(hover).text_color(fg))
                })
                .child(rotating_svg(
                    "arrows-left-right",
                    16.0,
                    angle_rad,
                    swap_color,
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.trigger_swap(cx);
                    cx.stop_propagation();
                }));
            let swap_wrapped = with_tooltip(
                div().id("swap-tip-wrap").child(swap_btn),
                "swap-languages-tip",
                swap_tip,
                palette,
            );

            let col_width =
                self.pair_src_w
                    .max(self.pair_tgt_w)
                    .max(if self.narrow { 122. } else { 136. });

            div()
                .flex()
                .min_w_0()
                .when(self.narrow, |row| row.w_full())
                .items_center()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(2.))
                        .when(self.narrow, |group| {
                            group.flex_1().max_w(px(col_width * 2. + 36.))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .when(self.narrow, |column| column.flex_1())
                                .when(!self.narrow, |d| d.w(px(col_width)))
                                .child(self.picker(PickerKind::Source, cx)),
                        )
                        .child(swap_wrapped)
                        .child(
                            div()
                                .min_w_0()
                                .when(self.narrow, |column| column.flex_1())
                                .when(!self.narrow, |d| d.w(px(col_width)))
                                .child(self.picker(PickerKind::Target, cx)),
                        ),
                )
                .child(
                    div()
                        .mx(px(if self.narrow { 4. } else { 12. }))
                        .w(px(1.))
                        .h(px(20.))
                        .flex_shrink_0()
                        .bg(rgb(palette.border.rgb())),
                )
                .child(self.picker(PickerKind::Style, cx))
                .into_any_element()
        };

        div()
            .flex()
            .items_center()
            .h(px(44.))
            .px(px(h_pad))
            .border_b_1()
            .border_color(rgb(palette.input.rgb()))
            .child(content)
    }
}

struct PickerButtonProps<'a> {
    kind: PickerKind,
    label: &'a str,
    choice: Option<&'a Choice>,
    open: bool,
    disabled: bool,
    narrow: bool,
    mode: Mode,
    scheme: ColorScheme,
    model_ready: bool,
    palette: &'a ThemePalette,
}

fn render_picker_button(props: PickerButtonProps<'_>) -> gpui_kit::base::Button {
    let PickerButtonProps {
        kind,
        label,
        choice,
        open,
        disabled,
        narrow,
        mode,
        scheme,
        model_ready,
        palette,
    } = props;
    let fg: Hsla = rgb(palette.foreground.rgb()).into();
    let muted: Hsla = rgb(palette.muted_foreground.rgb()).into();
    let is_model = kind == PickerKind::Model;
    let leading = choice.and_then(|c| c.leading.as_ref());
    let hide_label = narrow && (is_model || (kind == PickerKind::Style && leading.is_some()));

    let (btn_bg, btn_hover) = if is_model {
        if model_ready {
            let idle = gpui_kit::transparent_black();
            let active = hover_strong_bg(palette);
            let hover = hover_bg(palette);
            (if open { active } else { idle }, hover)
        } else {
            let idle = rgba_alpha(palette.muted, 0.70);
            let hover: Hsla = rgb(palette.muted.rgb()).into();
            (if open { hover } else { idle }, hover)
        }
    } else if scheme.is_dark() {
        let idle = rgba_alpha(palette.primary, 0.15);
        let hover = rgba_alpha(palette.primary, 0.26);
        let active = rgba_alpha(palette.primary, 0.36);
        (if open { active } else { idle }, hover)
    } else {
        let idle: Hsla = rgb(palette.card.rgb()).into();
        let hover: Hsla = rgb(mix_color_oklch(palette.card, palette.foreground, 0.05).rgb()).into();
        let active: Hsla =
            rgb(mix_color_oklch(palette.card, palette.foreground, 0.09).rgb()).into();
        (if open { active } else { idle }, hover)
    };

    let mut btn = gpui_kit::base::Button::new(("picker-btn", kind as usize))
        .flex()
        .min_w_0()
        .items_center()
        .justify_center()
        .rounded_full()
        .gap(px(8.))
        .disabled(disabled)
        .bg(btn_bg);

    btn = if is_model {
        let a11y_label: &'static str = ui_text!("composer.model");
        btn.h(px(36.))
            .max_w(px(224.))
            .px(px(12.))
            .text_role(TextRole::Control)
            .font_weight(FontWeight::NORMAL)
            .accessibility_label(a11y_label)
            .text_color(if !model_ready {
                rgba_alpha(palette.foreground, 0.80)
            } else if open {
                fg
            } else {
                muted
            })
    } else {
        let title = kind.title_for_mode(mode);
        let mut s = btn
            .h(px(32.))
            .pl(px(12.))
            .pr(px(10.))
            .text_role(TextRole::Secondary)
            .font_weight(FontWeight::NORMAL)
            .accessibility_label(format!(
                "{title}{}{label}",
                if crate::i18n::current_locale_id() == "ja" {
                    "："
                } else {
                    ": "
                }
            ))
            .text_color(fg);
        if matches!(kind, PickerKind::Source | PickerKind::Target) && mode != Mode::Learn {
            s = s.w_full();
        }
        if kind == PickerKind::Style {
            s = s.max_w(px(192.));
        }
        s
    };

    if open {
        btn = btn.border_2().border_color(rgb(palette.ring.rgb()));
    }
    if disabled {
        btn = btn.opacity(0.5);
    } else if is_model {
        btn = btn
            .cursor_pointer()
            .hover(move |s| s.bg(btn_hover).text_color(fg));
    } else {
        btn = btn.cursor_pointer().hover(move |s| s.bg(btn_hover));
    }

    if is_model {
        let icon_el: AnyElement = if !model_ready {
            div()
                .text_color(muted)
                .child(icon(I::Plug, 16.))
                .into_any_element()
        } else if let Some(lead) = leading {
            render_model_trigger_leading(lead, if open { fg } else { muted }).unwrap_or_else(|| {
                div()
                    .text_color(muted)
                    .child(icon(I::Plug, 16.))
                    .into_any_element()
            })
        } else {
            div()
                .text_color(muted)
                .child(icon(I::Plug, 16.))
                .into_any_element()
        };
        btn = btn.child(icon_el);
    } else if let Some(lead) = leading {
        btn = btn.child(render_sheet_leading(kind, lead, palette));
    }

    if !hide_label {
        btn = btn.child(
            div()
                .min_w_0()
                .truncate()
                .text_role(TextRole::Control)
                .when(!is_model, |text| text.relative().top(px(0.5)))
                .child(label.to_owned()),
        );
    }
    if !(is_model && narrow) {
        let caret = if is_model {
            div()
                .flex_shrink_0()
                .text_color(muted)
                .child(icon(I::CaretUpDown, 16.))
                .into_any_element()
        } else {
            PickerCaret {
                kind,
                open,
                color: muted,
            }
            .into_any_element()
        };
        btn = btn.child(caret);
    }
    btn
}

#[derive(IntoElement)]
struct PickerCaret {
    kind: PickerKind,
    open: bool,
    color: Hsla,
}

impl RenderOnce for PickerCaret {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(("picker-caret", self.kind as usize), cx, |_, _| {
            PresenceState::new(self.open)
        });
        let ease = PresenceTiming::new(150, Easing(0.4, 0., 0.2, 1.));
        let reduce_motion = cx.reduce_motion();
        let (progress, moving) = state.update(cx, |state, _| {
            state.sample_open(self.open, Instant::now(), (ease, ease), reduce_motion)
        });
        if moving {
            window.request_animation_frame();
        }
        rotating_svg("caret-down", 16., PI * progress, self.color)
    }
}

fn render_model_trigger_leading(leading: &PopoverLeading, color: Hsla) -> Option<AnyElement> {
    match leading {
        PopoverLeading::ColorLogo(id) => {
            let image = color_logo_image(id, 32)?;
            Some(
                img(image)
                    .w(px(16.))
                    .h(px(16.))
                    .flex_shrink_0()
                    .into_any_element(),
            )
        }
        PopoverLeading::MonoLogo(path) => Some(mono_logo_svg(path, 16.0, color).into_any_element()),
        PopoverLeading::Icon(lead) => Some(
            div()
                .flex_shrink_0()
                .text_color(color)
                .child(icon(lead.0, 16.))
                .into_any_element(),
        ),
        _ => None,
    }
}

fn render_sheet_leading(
    kind: PickerKind,
    leading: &PopoverLeading,
    palette: &ThemePalette,
) -> AnyElement {
    let fg: Hsla = rgb(palette.foreground.rgb()).into();
    let muted: Hsla = rgb(palette.muted_foreground.rgb()).into();
    match leading {
        PopoverLeading::Flag(code) => {
            if let Some(image) = flag_image(code, 40) {
                img(image)
                    .w(px(20.))
                    .h(px(20.))
                    .rounded_full()
                    .flex_shrink_0()
                    .into_any_element()
            } else {
                div()
                    .w(px(20.))
                    .h(px(20.))
                    .flex_shrink_0()
                    .into_any_element()
            }
        }
        PopoverLeading::Icon(lead) => {
            let (size, color) = if matches!(kind, PickerKind::Source | PickerKind::LearnKind) {
                (16.0, muted)
            } else {
                (18.0, fg)
            };
            div()
                .flex_shrink_0()
                .text_color(color)
                .child(icon(lead.0, size))
                .into_any_element()
        }
        PopoverLeading::Custom(text) => div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(20.))
            .flex_shrink_0()
            .text_role(TextRole::SectionHeading)
            .text_color(fg)
            .child(text.clone())
            .into_any_element(),
        _ => div().into_any_element(),
    }
}
