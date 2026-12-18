use crate::components::input::InputLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};

use super::TEXT_INSET;
use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{SmoothScrollExt, with_tooltip_shortcut},
    motion::rgba_alpha,
};
use gpui_kit::{
    AnyElement, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled, Window,
    base::{
        Button, Scrollbar,
        input::{Textarea, TextareaState},
    },
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::theme::ThemePalette;

// The textarea emits PressEnter even for a keystroke that inserted a newline.
pub(crate) fn submit_key(enter_to_send: bool, secondary: bool, shift: bool) -> bool {
    !shift && (enter_to_send || secondary)
}

pub(crate) fn chat_draft(
    placeholder: impl Into<SharedString>,
    submit_on_enter: bool,
    window: &mut Window,
    cx: &mut Context<TextareaState>,
) -> TextareaState {
    let placeholder = placeholder.into();
    TextareaState::new(window, cx)
        .input_label(placeholder.clone())
        .placeholder(placeholder)
        .submit_on_enter(submit_on_enter)
        .auto_grow(1, 14)
}

pub(crate) fn composer_card(palette: &ThemePalette) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .rounded(px(28.))
        .border_1()
        .border_color(rgb(palette.input.rgb()))
        // Tint only the shell, never the editor text, selection or actions.
        .bg(rgba_alpha(palette.content, 0.55))
}

pub(crate) fn chat_editor(
    draft: &Entity<TextareaState>,
    scroll: &ScrollHandle,
    available_height: f32,
) -> Div {
    let max_height = px(available_height * 0.40);
    div()
        .relative()
        .w_full()
        .max_h(max_height)
        .child(
            div()
                .id("composer-textarea-scroll")
                .w_full()
                .max_h(max_height)
                .overflow_y_scroll()
                .smooth_scroll(scroll)
                .child(
                    div()
                        .w_full()
                        .px(px(TEXT_INSET))
                        .pt(px(16.))
                        .pb(px(4.))
                        .text_role(TextRole::Body)
                        .child(Textarea::new(draft)),
                ),
        )
        .child(Scrollbar::vertical(scroll))
}

pub(crate) fn send_button(
    label: &'static str,
    is_pdf: bool,
    can_send: bool,
    actionable: bool,
    palette: &ThemePalette,
) -> Button {
    let hover: gpui_kit::Hsla = rgb(palette.primary_hover.rgb()).into();
    Button::new("submit")
        .h(px(40.))
        .min_w(px(40.))
        .when(is_pdf, |b| b.px(px(12.)).font_weight(FontWeight::MEDIUM))
        .text_role(TextRole::Control)
        .flex()
        .justify_center()
        .items_center()
        .rounded_full()
        .flex_shrink_0()
        .accessibility_label(label)
        .bg(rgb(palette.primary.rgb()))
        .text_color(rgb(palette.primary_foreground.rgb()))
        .disabled(!actionable)
        .when(!can_send, |b| b.opacity(0.50))
        .when(actionable, |b| {
            b.cursor_pointer().hover(move |s| s.bg(hover))
        })
        .when_else(
            is_pdf,
            |b| b.child(ui_text!("composer.controls.translation")),
            |b| b.child(icon(I::ArrowUp, 16.)),
        )
}

#[cfg(test)]
#[test]
fn only_submit_keys_send_a_draft() {
    for enter_to_send in [false, true] {
        assert_eq!(submit_key(enter_to_send, false, false), enter_to_send);
        assert!(submit_key(enter_to_send, true, false));
        assert!(!submit_key(enter_to_send, false, true));
        assert!(!submit_key(enter_to_send, true, true));
    }
}

pub(crate) fn send_shortcut(
    button: Button,
    label: &'static str,
    enter_to_send: bool,
    palette: &ThemePalette,
) -> AnyElement {
    let (wrapper, id, keys): (_, _, &[_]) = if enter_to_send {
        ("send-enter-wrap", "send-enter-tip", &["Enter"])
    } else {
        ("send-ctrl-wrap", "send-ctrl-tip", &["Ctrl", "Enter"])
    };
    with_tooltip_shortcut(div().id(wrapper).child(button), id, label, keys, palette)
        .into_any_element()
}
