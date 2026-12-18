use crate::typography::{TextRole, TextRoleExt};
use std::time::Instant;

use gpui_kit::{
    App, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, base::Button, div,
    prelude::FluentBuilder as _, px, relative, rgb,
};
use mumo_core::theme::ThemePalette;

use crate::{
    assets::{PhosphorIcon as I, icon},
    motion::{EASE, PresenceState, PresenceTiming, hover_bg, rgba_alpha},
};

const SONNER_TIMING: PresenceTiming = PresenceTiming::new(400, EASE);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastTone {
    Info,
    Success,
    Error,
}

#[derive(Clone, Debug)]
pub struct ToastMessage {
    pub id: u64,
    pub tone: ToastTone,
    pub text: String,
    pub title: Option<String>,
}

struct ToastAnim {
    last: Option<ToastMessage>,
    presence: PresenceState,
}

type ToastDismissHandler = Box<dyn Fn(&(), &mut Window, &mut App)>;

/// A floating notification, optionally reserving space above a form.
#[derive(IntoElement)]
pub struct MumoToast {
    id: ElementId,
    toast: Option<ToastMessage>,
    palette: ThemePalette,
    action: Option<Button>,
    on_dismiss: Option<ToastDismissHandler>,
    bottom: Option<f32>,
    in_flow: bool,
}

pub fn mumo_toast(
    id: impl Into<ElementId>,
    toast: Option<ToastMessage>,
    palette: &ThemePalette,
) -> MumoToast {
    MumoToast {
        id: id.into(),
        toast,
        palette: *palette,
        action: None,
        on_dismiss: None,
        bottom: None,
        in_flow: false,
    }
}

impl MumoToast {
    pub(crate) fn in_flow(mut self) -> Self {
        self.in_flow = true;
        self
    }

    pub fn bottom_offset(mut self, offset: f32) -> Self {
        self.bottom = Some(offset);
        self
    }

    pub fn action(mut self, button: Button) -> Self {
        self.action = Some(button);
        self
    }

    pub fn on_dismiss(mut self, handler: impl Fn(&(), &mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for MumoToast {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = self.toast.is_some();
        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        let state = window.use_keyed_state(
            crate::components::keyed_id("mumo-toast", &self.id),
            cx,
            |_, _| ToastAnim {
                last: None,
                presence: PresenceState::new(false),
            },
        );
        let (toast, factor, running) = state.update(cx, |state, _| {
            if let Some(toast) = self.toast {
                if state.last.as_ref().is_none_or(|last| last.id != toast.id) {
                    state.presence = PresenceState::new(false);
                }
                state.last = Some(toast);
            }
            let (factor, running) = state.presence.sample_open(
                open,
                now,
                (SONNER_TIMING, SONNER_TIMING),
                reduce_motion,
            );
            if !state.presence.is_mounted() {
                state.last = None;
            }
            (state.last.clone(), factor, running)
        });
        let Some(toast) = toast else {
            return div().into_any_element();
        };
        if running {
            window.request_animation_frame();
        }

        let is_error = toast.tone == ToastTone::Error;
        let (glyph, accent) = match toast.tone {
            ToastTone::Info => (I::Info, self.palette.status.info.color),
            ToastTone::Success => (I::CheckCircle, self.palette.chart[2]),
            ToastTone::Error => (I::WarningCircle, self.palette.destructive),
        };
        let accent_hsla: Hsla = rgb(accent.rgb()).into();
        let border_color: Hsla = if is_error {
            rgba_alpha(self.palette.destructive, 0.40)
        } else {
            rgb(self.palette.border.rgb()).into()
        };
        let text_color: Hsla = if is_error {
            rgb(self.palette.destructive.rgb()).into()
        } else {
            rgb(self.palette.popover_foreground.rgb()).into()
        };
        let hover = hover_bg(&self.palette);
        let narrow = window.viewport_size().width <= px(600.);
        let has_dismiss = self.on_dismiss.is_some();
        let dismiss = self.on_dismiss;

        let body = div()
            .id(self.id)
            .when(open, |body| body.occlude())
            .relative()
            .when(!self.in_flow, |body| body.top(relative(1. - factor)))
            .min_w_0()
            .when_else(narrow, |body| body.w_full(), |body| body.max_w(px(356.)))
            .flex()
            .when(is_error, |d| d.items_start())
            .when(!is_error, |d| d.items_center())
            .gap(px(10.))
            .pl(px(16.))
            .pr(px(if has_dismiss { 8. } else { 16. }))
            .py(px(if is_error { 10. } else { 8. }))
            .when_else(
                is_error,
                |body| body.rounded(px(22.)),
                |body| body.rounded_full(),
            )
            .bg(rgb(self.palette.popover.rgb()))
            .border_1()
            .border_color(border_color)
            .when_else(
                self.in_flow,
                |body| body.shadow_sm(),
                |body| body.shadow_lg(),
            )
            .opacity(factor)
            .child(
                div()
                    .flex_shrink_0()
                    .when(is_error, |d| d.mt(px(2.)))
                    .text_color(accent_hsla)
                    .child(icon(glyph, 16.)),
            )
            .child(
                div()
                    .id(("toast-message", toast.id as usize))
                    .role(if is_error {
                        gpui_kit::Role::Alert
                    } else {
                        gpui_kit::Role::Status
                    })
                    .aria_label(SharedString::from(toast.text.clone()))
                    .max_h(window.viewport_size().height * 0.30)
                    .overflow_y_scroll()
                    .when(narrow, |text| text.flex_1())
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .text_role(TextRole::UiBody)
                    .text_color(text_color)
                    .when_some(toast.title, |col, title| {
                        col.child(
                            div()
                                .flex_shrink_0()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                    })
                    .child(div().flex_shrink_0().child(SharedString::from(toast.text))),
            )
            .when_some(self.action, |body, button| {
                body.child(button.disabled(!open))
            })
            .when_some(dismiss, |box_el, cb| {
                box_el.child(
                    Button::new("toast-dismiss")
                        .accessibility_label(ui_text!("components.dismiss_notification"))
                        .w(px(24.))
                        .h(px(24.))
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .disabled(!open)
                        .cursor_pointer()
                        .text_color(rgb(self.palette.muted_foreground.rgb()))
                        .hover(move |s| s.bg(hover).text_color(rgb(self.palette.foreground.rgb())))
                        .child(icon(I::X, 16.))
                        .on_click(move |_, window, cx| {
                            if open {
                                cb(&(), window, cx);
                            }
                        }),
                )
            });
        div()
            .when_else(
                self.in_flow,
                |el| el.w_full().flex_shrink_0().px(px(16.)).py(px(6.)),
                |el| {
                    el.absolute()
                        .bottom(px(self.bottom.unwrap_or(if narrow { 16. } else { 24. })))
                        .left(px(16.))
                        .right(px(16.))
                },
            )
            .flex()
            .justify_center()
            .child(body)
            .into_any_element()
    }
}
