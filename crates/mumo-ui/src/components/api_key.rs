use crate::{
    assets::PhosphorIcon as I,
    components::{ButtonSize, mumo_icon_button},
    settings::parts::input_shell,
};
use gpui_kit::{
    Context, Div, Entity, ParentElement, Styled,
    base::input::{Input, InputState},
    div,
    prelude::FluentBuilder as _,
    px,
};
use mumo_core::theme::ThemePalette;

pub(crate) fn api_key_input<V: 'static>(
    id: &'static str,
    input: &Entity<InputState>,
    busy: bool,
    p: &ThemePalette,
    cx: &Context<V>,
) -> Div {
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
                        ui_text!("settings.providers.provider_editor_subpage.show_key")
                    } else {
                        ui_text!("settings.providers.provider_editor_subpage.hide_key")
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
