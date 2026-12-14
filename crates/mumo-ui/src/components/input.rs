use crate::{
    assets::PhosphorIcon as I,
    components::{ButtonSize, mumo_icon_button},
    motion::rgba_alpha,
};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, IntoElement, ParentElement, Styled, Window,
    base::input::{Input, InputState},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::theme::ThemePalette;

pub fn input_shell(palette: &ThemePalette, child: impl IntoElement) -> Div {
    div()
        .w_full()
        .min_w_0()
        .rounded_full()
        .border_1()
        .border_color(rgba_alpha(palette.input, 0.48))
        .bg(rgb(palette.input_background.rgb()))
        .px(px(12.))
        .py(px(7.))
        .child(child)
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SecretInput(Entity<InputState>);

impl SecretInput {
    pub(crate) fn new<V: 'static>(
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        Self(cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .masked(true)
        }))
    }

    pub(crate) fn field(&self) -> &Entity<InputState> {
        &self.0
    }

    pub(crate) fn render<V: 'static>(
        &self,
        id: &'static str,
        busy: bool,
        p: &ThemePalette,
        cx: &Context<V>,
    ) -> Div {
        let input = self.field();
        let masked = input.read(cx).presentation().is_masked();
        let field = input.clone();
        input_shell(
            p,
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().min_w_0().child(Input::new(input)))
                .child(
                    mumo_icon_button(
                        id,
                        if masked { I::Eye } else { I::EyeSlash },
                        if masked {
                            ui_text!("common.show_secret")
                        } else {
                            ui_text!("common.hide_secret")
                        },
                        ButtonSize::IconXs,
                        p,
                    )
                    .disabled(busy)
                    .on_click(cx.listener(move |_, _, window, cx| {
                        field.update(cx, |state, cx| state.toggle_masked(window, cx));
                        cx.notify();
                    })),
                ),
        )
        .when(busy, |d| d.opacity(0.55))
    }
}
