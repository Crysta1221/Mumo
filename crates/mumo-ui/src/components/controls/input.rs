use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};
use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{ButtonSize, ButtonVariant, mumo_button, mumo_icon_button},
    motion::rgba_alpha,
};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, IntoElement, ParentElement, Styled, Window,
    base::input::{Input, InputAccessibility, InputState},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::theme::ThemePalette;

pub(crate) trait InputLabelExt: Sized {
    fn input_label(self, label: impl Into<gpui_kit::SharedString>) -> Self;
}

impl<M: gpui_kit::base::input::InputModeKind> InputLabelExt
    for gpui_kit::base::input::InputBaseState<M>
{
    fn input_label(mut self, label: impl Into<gpui_kit::SharedString>) -> Self {
        self.set_accessibility(
            InputAccessibility::new(Some(if M::MULTI_LINE {
                gpui_kit::Role::MultilineTextInput
            } else {
                gpui_kit::Role::TextInput
            }))
            .with_label(Some(label.into())),
        );
        self
    }
}

pub fn input_shell(palette: &ThemePalette, child: impl IntoElement) -> Div {
    div()
        .text_role(TextRole::UiBody)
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApiKeyAction {
    Edit,
    Cancel,
    Delete,
}

pub(crate) struct ApiKeyState {
    pub(crate) saved: bool,
    pub(crate) editing: bool,
    pub(crate) invalid: bool,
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
            let mut input = InputState::new(window, cx)
                .placeholder(placeholder)
                .masked(true);
            input.set_accessibility(
                InputAccessibility::new(Some(gpui_kit::Role::PasswordInput))
                    .with_label(Some(ui_text!("settings.providers.form.api_key").into()))
                    .with_value_exposed(false),
            );
            input
        }))
    }

    pub(crate) fn field(&self) -> &Entity<InputState> {
        &self.0
    }

    pub(crate) fn clear<V: 'static>(&self, window: &mut Window, cx: &mut Context<V>) {
        self.field().update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.set_masked(true, window, cx);
        });
    }

    pub(crate) fn api_key_row<V: 'static>(
        &self,
        state: ApiKeyState,
        busy: bool,
        p: &ThemePalette,
        cx: &Context<V>,
        action: fn(&mut V, ApiKeyAction, &mut Window, &mut Context<V>),
    ) -> Div {
        let ApiKeyState {
            saved,
            editing,
            invalid,
        } = state;
        let stored = saved && !editing;
        let field = if stored {
            input_shell(
                p,
                div()
                    .min_h(px(20.))
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child("••••••••••"),
            )
            .opacity(0.65)
        } else {
            self.render("provider-key-reveal", busy, invalid, p, cx)
        };
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().child(field))
            .when(editing, |row| {
                row.child(
                    mumo_button(
                        "provider-cancel-key-edit",
                        ButtonVariant::Ghost,
                        ButtonSize::Default,
                        p,
                    )
                    .disabled(busy)
                    .text_label(ui_text!("common.cancel"))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        action(view, ApiKeyAction::Cancel, window, cx);
                    })),
                )
            })
            .when(stored, |row| {
                row.child(
                    mumo_icon_button(
                        "provider-edit-key",
                        I::PencilSimple,
                        ui_text!("settings.providers.form.edit_key"),
                        ButtonSize::Icon,
                        p,
                    )
                    .disabled(busy)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        action(view, ApiKeyAction::Edit, window, cx);
                    })),
                )
                .child(
                    mumo_button(
                        "provider-del-key-btn",
                        ButtonVariant::Destructive,
                        ButtonSize::Icon,
                        p,
                    )
                    .accessibility_label(ui_text!("settings.providers.form.save_key_delete"))
                    .child(icon(I::Trash, 16.))
                    .disabled(busy)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        action(view, ApiKeyAction::Delete, window, cx);
                    })),
                )
            })
    }

    pub(crate) fn render<V: 'static>(
        &self,
        id: &'static str,
        busy: bool,
        invalid: bool,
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
        .when(invalid, |d| d.border_color(rgb(p.destructive.rgb())))
        .when(busy, |d| d.opacity(0.55))
    }
}
