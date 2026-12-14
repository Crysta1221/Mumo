use super::*;
use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, SelectOption, input::input_shell, mumo_button, mumo_select,
    },
    settings::parts::field_label,
};
use gpui_kit::{
    Div, ParentElement, SharedString, Styled, base::input::Input, div, prelude::FluentBuilder as _,
    px,
};
use mumo_core::theme::{ColorScheme, ThemePalette};

type Access<V> = fn(&mut V) -> Option<&mut ProviderOptions>;

impl ProviderOptions {
    pub(crate) fn render<V: 'static>(
        &self,
        auth_fields: Div,
        busy: bool,
        p: ThemePalette,
        scheme: ColorScheme,
        editor: Access<V>,
        cx: &mut Context<V>,
    ) -> (Div, Div) {
        let auth_label = ui_text!("settings.providers.open_provider_editor.auth");
        let mut auth_fields = auth_fields.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field_label(auth_label, &p))
                .child(
                    mumo_select(
                        "provider-auth-mode",
                        AUTH_OPTIONS
                            .iter()
                            .filter(|(mode, _, _)| *mode != AuthMode::OAuth)
                            .map(|(_, key, label)| SelectOption::new(*key, label()))
                            .collect(),
                        auth_mode_key(self.auth_mode),
                        &p,
                        scheme,
                    )
                    .w_full(true)
                    .disabled(busy)
                    .accessibility_label(auth_label)
                    .on_change(cx.listener(move |this, key, _, cx| {
                        if let Some((mode, _, _)) =
                            AUTH_OPTIONS.iter().find(|(_, value, _)| value == key)
                            && let Some(options) = editor(this)
                        {
                            options.auth_mode = *mode;
                            cx.notify();
                        }
                    })),
                ),
        );

        if self.auth_mode == AuthMode::CustomHeader {
            auth_fields = auth_fields.child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label(
                                ui_text!("settings.providers.open_provider_editor.header"),
                                &p,
                            ))
                            .child(
                                input_shell(&p, Input::new(&self.auth_header_name))
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label(
                                ui_text!(
                                    "settings.providers.provider_editor_subpage.field_label_2"
                                ),
                                &p,
                            ))
                            .child(
                                input_shell(&p, Input::new(&self.auth_header_prefix))
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                    ),
            );
        }

        let connection_fields = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(kv_editor_block(
                (
                    ui_text!("settings.providers.provider_editor_subpage.custom_header"),
                    ui_text!("settings.providers.provider_editor_subpage.header_add"),
                ),
                false,
                busy,
                &self.custom_headers,
                &p,
                editor,
                cx,
            ))
            .child(kv_editor_block(
                (
                    ui_text!("settings.providers.provider_editor_subpage.query"),
                    ui_text!("settings.providers.provider_editor_subpage.add"),
                ),
                true,
                busy,
                &self.query_params,
                &p,
                editor,
                cx,
            ));

        (auth_fields, connection_fields)
    }
}

fn kv_editor_block<V: 'static>(
    (label, add_label): (&'static str, &'static str),
    is_query: bool,
    busy: bool,
    rows: &[PairInputRow],
    p: &mumo_core::theme::ThemePalette,
    editor: Access<V>,
    cx: &mut Context<V>,
) -> Div {
    let mut col = div().flex().flex_col().gap(px(6.)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(field_label(label, p))
            .child(
                mumo_button(
                    SharedString::from(format!("kv-add-{label}")),
                    ButtonVariant::Ghost,
                    ButtonSize::Default,
                    p,
                )
                .disabled(busy)
                .accessibility_label(add_label)
                .child(icon(I::Plus, 15.))
                .child(add_label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(options) = editor(this) {
                        options.rows_mut(is_query).push(PairInputRow::new(
                            is_query,
                            String::new(),
                            String::new(),
                            window,
                            cx,
                        ));
                        cx.notify();
                    }
                })),
            ),
    );

    for (index, row) in rows.iter().enumerate() {
        col =
            col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_1().min_w_0().child(
                        input_shell(p, Input::new(&row.name)).when(busy, |d| d.opacity(0.55)),
                    ))
                    .child(div().flex_1().min_w_0().child(
                        input_shell(p, Input::new(&row.value)).when(busy, |d| d.opacity(0.55)),
                    ))
                    .child(
                        mumo_button(
                            SharedString::from(format!("kv-del-{label}-{index}")),
                            ButtonVariant::Destructive,
                            ButtonSize::Icon,
                            p,
                        )
                        .accessibility_label(ui_text!("common.delete"))
                        .child(icon(I::Trash, 16.))
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(options) = editor(this) {
                                let rows = options.rows_mut(is_query);
                                if index < rows.len() {
                                    rows.remove(index);
                                }
                                cx.notify();
                            }
                        })),
                    ),
            );
    }

    col
}
