use crate::typography::{TextRole, TextRoleExt};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, canvas, div,
    prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::theme::ThemePalette;

use crate::{
    assets::{PhosphorIcon, icon},
    motion::{EASE_SPRING, Transition, rgba_alpha},
};

const SEGMENT_DURATION: Duration = Duration::from_millis(320);

type SelectHandler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SegmentedSize {
    Sm,
    #[default]
    Default,
    Lg,
}

impl SegmentedSize {
    const fn item_height_px(self) -> f32 {
        match self {
            Self::Sm => 24.0,
            Self::Default => 28.0,
            Self::Lg => 32.0,
        }
    }

    const fn text_role(self) -> TextRole {
        match self {
            Self::Sm => TextRole::ControlCompact,
            Self::Default => TextRole::Secondary,
            Self::Lg => TextRole::Control,
        }
    }
}

struct SegmentedState {
    pill: Transition<2>,
    rail_left: f32,
    rects: Vec<(f32, f32)>,
    initialized: bool,
}

/// Animated pill segmented control.
#[derive(IntoElement)]
pub struct SegmentedControl {
    id: ElementId,
    options: Vec<SharedString>,
    selected: usize,
    icons: Vec<PhosphorIcon>,
    primary: bool,
    disabled: bool,
    size: SegmentedSize,
    palette: ThemePalette,
    on_select: Option<SelectHandler>,
}

pub fn mumo_segmented<I, S>(
    id: impl Into<ElementId>,
    options: I,
    selected: usize,
    palette: &ThemePalette,
) -> SegmentedControl
where
    I: IntoIterator<Item = S>,
    S: Into<SharedString>,
{
    SegmentedControl {
        id: id.into(),
        options: options.into_iter().map(Into::into).collect(),
        selected,
        icons: Vec::new(),
        primary: false,
        disabled: false,
        size: SegmentedSize::Default,
        palette: *palette,
        on_select: None,
    }
}

impl SegmentedControl {
    pub fn icons(mut self, icons: impl IntoIterator<Item = PhosphorIcon>) -> Self {
        self.icons = icons.into_iter().collect();
        self
    }

    pub fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn size(mut self, size: SegmentedSize) -> Self {
        self.size = size;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for SegmentedControl {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let count = self.options.len();
        let selected = self.selected.min(count.saturating_sub(1));
        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        let dark = self.palette.is_dark();

        let state = window.use_keyed_state(
            crate::components::keyed_id("mumo-segmented", &self.id),
            cx,
            |_, _| SegmentedState {
                pill: Transition::new([3.0, 48.0]),
                rail_left: 0.0,
                rects: vec![(3.0, 48.0); count],
                initialized: false,
            },
        );

        let ((pill_left, pill_width), running, initialized) = state.update(cx, |s, _| {
            if s.rects.len() != count {
                s.rects = vec![(3.0, 48.0); count];
                s.initialized = false;
            }
            let target = s.rects.get(selected).copied().unwrap_or((3.0, 48.0));
            let target_arr = [target.0, target.1];
            if !s.initialized || reduce_motion {
                s.pill = Transition::new(target_arr);
                (target, false, s.initialized)
            } else {
                s.pill
                    .retarget(target_arr, now, SEGMENT_DURATION, EASE_SPRING);
                let (vals, running) = s.pill.sample(now, SEGMENT_DURATION, EASE_SPRING);
                ((vals[0], vals[1]), running, s.initialized)
            }
        });
        if running && !reduce_motion {
            window.request_animation_frame();
        }

        let track_bg = if dark {
            rgba_alpha(self.palette.background, 0.60)
        } else {
            rgb(self.palette.muted.rgb()).into()
        };
        let active_pill_bg: Hsla = if self.primary {
            rgb(self.palette.primary.rgb()).into()
        } else if dark {
            rgb(self.palette.secondary.rgb()).into()
        } else {
            rgb(self.palette.card.rgb()).into()
        };
        let active_ring = rgba_alpha(self.palette.foreground, if dark { 0.10 } else { 0.08 });
        let fg: Hsla = rgb(self.palette.foreground.rgb()).into();
        let muted_fg: Hsla = rgb(self.palette.muted_foreground.rgb()).into();
        let active_fg = if self.primary {
            rgb(self.palette.primary_foreground.rgb()).into()
        } else {
            fg
        };
        let item_h = self.size.item_height_px();
        let item_text = self.size.text_role();

        let rail_state = state.clone();
        let mut root = div()
            .id(self.id.clone())
            .min_w_0()
            .relative()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded_full()
            .bg(track_bg)
            .when(self.disabled, |box_el| box_el.opacity(0.50))
            // Track rail origin so each tab records its offset relative to the pill container.
            .child(
                canvas(
                    move |bounds, _, cx| {
                        rail_state.update(cx, |s, _| {
                            s.rail_left = f32::from(bounds.origin.x);
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .when(initialized && count > 0, |box_el| {
                box_el.child(
                    div()
                        .absolute()
                        .top(px(3.))
                        .bottom(px(3.))
                        .left(px(pill_left))
                        .w(px(pill_width))
                        .rounded_full()
                        .bg(active_pill_bg)
                        .when(!self.primary, |pill| {
                            pill.border_1().border_color(active_ring)
                        })
                        .shadow_xs(),
                )
            });

        for (index, label) in self.options.into_iter().enumerate() {
            let active = index == selected;
            let tab_state = state.clone();
            let on_select = self.on_select.clone();
            let disabled = self.disabled;
            let item_id: ElementId = crate::components::indexed_id(&self.id, index);

            root = root.child(
                gpui_kit::base::Button::new(item_id)
                    .accessibility_label(label.clone())
                    .aria_toggled(active.into())
                    .disabled(disabled)
                    .focus_visible(|style| style.underline())
                    .min_w_0()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(item_h))
                    .px(px(12.))
                    .rounded_full()
                    .when(!disabled, |btn| btn.cursor_pointer())
                    .text_role(item_text)
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { active_fg } else { muted_fg })
                    .when(!active && !disabled, |btn| {
                        btn.hover(move |style| style.text_color(fg))
                    })
                    .when(!initialized && active, |btn| {
                        btn.bg(active_pill_bg)
                            .when(!self.primary, |pill| {
                                pill.border_1().border_color(active_ring)
                            })
                            .shadow_xs()
                    })
                    .when(!disabled, |btn| {
                        btn.on_click(move |_, window, cx| {
                            if let Some(handler) = &on_select {
                                handler(&index, window, cx);
                            }
                        })
                    })
                    .when_some(self.icons.get(index).copied(), |button, glyph| {
                        button.gap(px(6.)).child(icon(glyph, 14.))
                    })
                    .child(div().min_w_0().truncate().child(label))
                    .child(
                        canvas(
                            move |bounds, _, cx| {
                                tab_state.update(cx, |s, _| {
                                    let left = (f32::from(bounds.origin.x) - s.rail_left).max(0.0);
                                    let width = f32::from(bounds.size.width).max(1.0);
                                    if let Some(slot) = s.rects.get_mut(index) {
                                        let changed = slot.0 != left || slot.1 != width;
                                        *slot = (left, width);
                                        if !s.initialized && index == selected {
                                            s.pill = Transition::new([left, width]);
                                            s.initialized = true;
                                        } else if changed && index == selected {
                                            s.pill.retarget(
                                                [left, width],
                                                Instant::now(),
                                                SEGMENT_DURATION,
                                                EASE_SPRING,
                                            );
                                        }
                                    }
                                });
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    ),
            );
        }

        root
    }
}
