use crate::components::MumoPopover;
use crate::components::SmoothScrollExt;
use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};

use std::rc::Rc;

use gpui_kit::{
    Anchor, App, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window,
    base::{Button, PopoverState, Scrollbar},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::theme::{ColorScheme, ThemePalette};

use crate::{
    assets::{PhosphorIcon as I, icon},
    motion::{hover_bg, mix_color_oklch, rgba_alpha},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SelectSize {
    #[default]
    Default,
    Sm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption {
    pub value: String,
    pub label: SharedString,
    pub disabled: bool,
}

impl SelectOption {
    pub fn new(value: impl Into<String>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

type ChangeHandler = Rc<dyn Fn(&String, &mut Window, &mut App)>;

struct SelectScrollState {
    scroll: ScrollHandle,
}

/// Accessible dropdown select.
#[derive(IntoElement)]
pub struct MumoSelect {
    id: ElementId,
    options: Vec<SelectOption>,
    selected: String,
    placeholder: SharedString,
    size: SelectSize,
    disabled: bool,
    min_w_px: Option<f32>,
    width_px: Option<f32>,
    full_width: bool,
    anchor: Anchor,
    palette: ThemePalette,
    scheme: ColorScheme,
    accessibility_label: Option<SharedString>,
    on_change: Option<ChangeHandler>,
}

pub fn mumo_select(
    id: impl Into<ElementId>,
    options: Vec<SelectOption>,
    selected: impl Into<String>,
    palette: &ThemePalette,
    scheme: ColorScheme,
) -> MumoSelect {
    MumoSelect {
        id: id.into(),
        options,
        selected: selected.into(),
        placeholder: ui_text!("components.select.placeholder").into(),
        size: SelectSize::Default,
        disabled: false,
        min_w_px: None,
        width_px: None,
        full_width: false,
        anchor: Anchor::TopLeft,
        palette: *palette,
        scheme,
        accessibility_label: None,
        on_change: None,
    }
}

impl MumoSelect {
    pub fn size(mut self, size: SelectSize) -> Self {
        self.size = size;
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn min_w(mut self, min_w_px: f32) -> Self {
        self.min_w_px = Some(min_w_px);
        self
    }

    pub fn width(mut self, width_px: f32) -> Self {
        self.width_px = Some(width_px);
        self
    }

    pub fn w_full(mut self, full: bool) -> Self {
        self.full_width = full;
        self
    }

    pub fn anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&String, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for MumoSelect {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = self.palette;
        let dark = self.scheme.is_dark();
        let selected_label = self
            .options
            .iter()
            .find(|opt| opt.value == self.selected && !opt.disabled)
            .or_else(|| self.options.iter().find(|opt| opt.value == self.selected))
            .map(|opt| opt.label.clone());
        let is_placeholder = selected_label.is_none();
        let shown_text = selected_label.unwrap_or_else(|| self.placeholder.clone());

        let fg: Hsla = rgb(palette.foreground.rgb()).into();
        let muted_fg: Hsla = rgb(palette.muted_foreground.rgb()).into();
        let control_border = rgba_alpha(palette.foreground, 0.14);
        let idle_bg: Hsla = rgb(palette.input_background.rgb()).into();
        let fill = |alpha| -> Hsla {
            rgb(mix_color_oklch(palette.input_background, palette.foreground, alpha).rgb()).into()
        };
        let hover_fill = fill(palette.hover_alpha);
        let open_fill = fill(palette.hover_strong_alpha);
        let height = match self.size {
            SelectSize::Default => 36.0,
            SelectSize::Sm => 32.0,
        };
        let min_w = self.min_w_px;
        let width = self.width_px;
        let full_width = self.full_width;
        let disabled = self.disabled;
        let trigger_id = crate::components::keyed_id("mumo-select-trigger", &self.id);
        let accessibility_label = self
            .accessibility_label
            .unwrap_or_else(|| shown_text.clone());

        let focus = window
            .use_keyed_state(trigger_id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let build_trigger = move |open: bool| {
            let mut trig = Button::new(trigger_id.clone())
                .accessibility_label(accessibility_label.clone())
                .when(!disabled, |button| {
                    button.popover_trigger(open, focus.clone())
                })
                .focus_visible(move |style| style.border_color(rgb(palette.ring.rgb())))
                .aria_value(shown_text.clone())
                .disabled(disabled)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .h(px(height))
                .px(px(12.))
                .rounded_full()
                .border_1()
                .border_color(control_border)
                .bg(if open { open_fill } else { idle_bg })
                .text_role(TextRole::Control)
                .when_some(min_w, |d, w| d.min_w(px(w)))
                .when_some(width, |d, w| d.w(px(w)))
                .when(full_width, |d| d.w_full())
                .when(disabled, |d| d.opacity(0.50))
                .when(!disabled && !open, |d| {
                    d.cursor_pointer().hover(move |s| s.bg(hover_fill))
                })
                .when(!disabled && open, |d| d.cursor_pointer())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(if is_placeholder { muted_fg } else { fg })
                        .child(shown_text.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(muted_fg)
                        .child(icon(I::CaretUpDown, 16.)),
                );
            if open {
                trig = trig.border_color(rgb(palette.ring.rgb()));
            }
            trig
        };

        if self.disabled {
            return div()
                .id(self.id)
                .child(build_trigger(false))
                .into_any_element();
        }

        let scroll_state = window.use_keyed_state(
            crate::components::keyed_id("mumo-select-scroll", &self.id),
            cx,
            |_, _| SelectScrollState {
                scroll: ScrollHandle::new(),
            },
        );
        let scroll = scroll_state.read(cx).scroll.clone();
        let options = self.options;
        let selected_val = self.selected;
        let on_change = self.on_change;
        let ring_color = rgba_alpha(palette.foreground, if dark { 0.10 } else { 0.05 });
        let item_hover = hover_bg(&palette);
        let available = crate::components::overlays::popover::popover_bounds(window).size;
        let menu_height = px(288.).min(available.height);
        let min_menu_w = px(width.or(min_w).unwrap_or(144.0)).min(available.width);
        let popup_id = crate::components::keyed_id("mumo-select-popover", &self.id);
        let opt_base_id = crate::components::keyed_id("mumo-select-opt", &self.id);
        let scroll_body_id = crate::components::keyed_id("mumo-select-scroll-body", &self.id);

        let anchor = self.anchor;
        MumoPopover::new(popup_id.clone())
            .when(full_width, |popover| popover.w_full())
            .anchor(anchor)
            .offset(px(4.))
            .trigger_with(move |open, _, _| build_trigger(open).into_any_element())
            .content(move |_, _, cx| {
                let popover_weak = cx.weak_entity();
                let mut list = div().flex().flex_col().gap(px(1.)).p(px(4.));
                for (index, opt) in options.iter().enumerate() {
                    let is_selected = opt.value == selected_val;
                    let val = opt.value.clone();
                    let label = opt.label.clone();
                    let opt_disabled = opt.disabled;
                    let on_change = on_change.clone();
                    let popover_weak = popover_weak.clone();

                    list = list.child(
                        Button::new(crate::components::indexed_id(&opt_base_id, index))
                            .accessibility_label(label.clone())
                            .aria_toggled(is_selected.into())
                            .disabled(opt_disabled)
                            .relative()
                            .flex()
                            .items_center()
                            .justify_start()
                            .w_full()
                            .rounded(px(14.))
                            .py(px(8.))
                            .pl(px(12.))
                            .pr(px(32.))
                            .text_role(TextRole::Control)
                            .text_color(rgb(palette.popover_foreground.rgb()))
                            .when(is_selected, |d| d.font_weight(FontWeight::MEDIUM))
                            .when(opt_disabled, |d| d.opacity(0.50))
                            .when(!opt_disabled, |d| {
                                d.cursor_pointer()
                                    .hover(move |s| s.bg(item_hover).text_color(fg))
                                    .on_click(move |_, window, cx| {
                                        if let Some(pop) = popover_weak.upgrade() {
                                            let _: () =
                                                pop.update(cx, |p: &mut PopoverState, cx| {
                                                    p.dismiss(window, cx);
                                                });
                                        }
                                        if let Some(cb) = &on_change {
                                            cb(&val, window, cx);
                                        }
                                    })
                            })
                            .child(div().flex_1().min_w_0().truncate().child(label))
                            .when(is_selected, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .right(px(8.))
                                        .flex()
                                        .items_center()
                                        .text_color(fg)
                                        .child(icon(I::Check, 16.)),
                                )
                            }),
                    );
                }

                div()
                    .min_w(min_menu_w)
                    .max_w(available.width)
                    .max_h(menu_height)
                    .rounded(px(18.))
                    .bg(rgb(palette.popover.rgb()))
                    .text_color(rgb(palette.popover_foreground.rgb()))
                    .border_1()
                    .border_color(ring_color)
                    .shadow_lg()
                    .overflow_hidden()
                    .child(
                        div()
                            .relative()
                            .max_h(menu_height)
                            .child(
                                div()
                                    .id(scroll_body_id.clone())
                                    .max_h(menu_height)
                                    .overflow_y_scroll()
                                    .smooth_scroll(&scroll)
                                    .child(list),
                            )
                            .child(Scrollbar::vertical(&scroll)),
                    )
                    .into_any_element()
            })
            .into_any_element()
    }
}
