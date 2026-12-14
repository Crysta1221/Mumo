use crate::components::{ListPopoverList, reveal::reveal_lazy};
use crate::settings::*;
use crate::turn_config::{Model, load_models};
use crate::{
    components::model_picker::{ModelPicker, model_pickers},
    turn_config::roles::{Role, role_allows, role_pin, set_role_pin},
};
impl Role {
    fn settings_label(self) -> &'static str {
        match self {
            Self::Translate => ui_text!("common.translate"),
            Self::Talk => ui_text!("settings.models.chat"),
            Self::Learn => ui_text!("common.learn"),
            Self::Snapshot => ui_text!("common.snapshot"),
        }
    }
}
impl SettingsView {
    pub(in crate::settings) fn begin_models(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = self.store.snapshot();
        // Expand individual overrides automatically if any non-translate override is already configured.
        let translate_pin = role_pin(&settings, Role::Translate);
        self.models_overrides_open =
            [Role::Talk, Role::Learn, Role::Snapshot]
                .into_iter()
                .any(|role| {
                    let pin = role_pin(&settings, role);
                    pin.is_some() && pin != translate_pin
                });
        self.model_pickers = Some(model_pickers(
            ui_text!("settings.models.model"),
            window,
            cx,
            Self::assign_role,
        ));
    }

    /// Writes the role pin to `roleModels.<role>`, removing the key when unassigned.
    pub(in crate::settings) fn assign_role(
        &mut self,
        role: Role,
        reference: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.change(
            SettingsChange::Models,
            |settings| set_role_pin(settings, role, reference),
            cx,
        );
    }

    pub(in crate::settings) fn models_page(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let Some(pickers) = &self.model_pickers else {
            return div().into_any_element();
        };
        let settings = self.store.snapshot();
        let models = load_models(&self.paths, &settings);
        if models.is_empty() {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.))
                .py(px(40.))
                .child(
                    div()
                        .text_size(px(14.))
                        .text_color(rgb(p.muted_foreground.rgb()))
                        .child(ui_text!("settings.models.models_page.model")),
                )
                .child(
                    mumo_button(
                        "models-open-providers",
                        ButtonVariant::Outline,
                        ButtonSize::Default,
                        &p,
                    )
                    .child(ui_text!("settings.models.models_page.provider_settings"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.navigate(SettingsSection::Providers, true, window, cx)
                    })),
                )
                .into_any_element();
        }
        let stack_controls = window.viewport_size().width < px(640.);
        let has_chat_model = models.iter().any(|m| role_allows(m, Role::Talk));

        let translate_card = parts::group_surface(&p).child(self.role_row(
            Role::Translate,
            &pickers[0],
            &settings,
            &models,
            false,
            stack_controls,
            cx,
        ));

        let overrides_open = self.models_overrides_open;
        let weak = cx.entity().downgrade();
        let overrides_body = reveal_lazy(
            "settings-models-overrides",
            overrides_open,
            move |window, cx| {
                weak.update(cx, |this, cx| {
                    let Some(pickers) = &this.model_pickers else {
                        return div().into_any_element();
                    };
                    let settings = this.store.snapshot();
                    let models = load_models(&this.paths, &settings);
                    let stack_controls = window.viewport_size().width < px(640.);
                    parts::group_surface(&this.palette)
                        .children(
                            [Role::Talk, Role::Learn, Role::Snapshot]
                                .into_iter()
                                .enumerate()
                                .map(|(offset, role)| {
                                    this.role_row(
                                        role,
                                        &pickers[offset + 1],
                                        &settings,
                                        &models,
                                        offset > 0,
                                        stack_controls,
                                        cx,
                                    )
                                }),
                        )
                        .into_any_element()
                })
                .unwrap_or_else(|_| div().into_any_element())
            },
        );

        let mut root = div().flex().flex_col().gap(px(14.)).child(translate_card);

        if !has_chat_model {
            root = root.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(parts::surface_border(&p))
                    .bg(rgba_alpha(p.muted, 0.45))
                    .child(
                        div()
                            .pt(px(2.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(icon(I::Info, 15.)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(ui_text!("settings.models.translation_only_notice")),
                    ),
            );
        }

        root = root.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .items_start()
                .child(
                    mumo_button(
                        "settings-models-overrides-toggle",
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        &p,
                    )
                    .child(icon(
                        if overrides_open {
                            I::CaretDown
                        } else {
                            I::CaretRight
                        },
                        13.,
                    ))
                    .child(ui_text!("settings.models.customize_roles"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.models_overrides_open = !this.models_overrides_open;
                        cx.notify();
                    })),
                )
                .child(div().w_full().child(overrides_body)),
        );

        root.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn role_row(
        &self,
        role: Role,
        picker: &Entity<ListPopoverList>,
        settings: &SettingsFile,
        models: &[Model],
        divider: bool,
        stack_controls: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let (control, missing_pin) = ModelPicker {
            role,
            picker,
            unassigned: unassigned_label(role),
            accessible: ui_fmt!("settings.models.role_row.model", role.settings_label()),
            stack_controls,
        }
        .render(settings, models, p, cx);
        parts::group_row(&p, divider)
            .flex_col()
            .items_stretch()
            .justify_center()
            .min_h(px(0.))
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .when_else(
                        stack_controls,
                        |row| row.flex_col().items_stretch(),
                        |row| row.items_center().justify_between(),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(role.settings_label()),
                    )
                    .child(control),
            )
            .when(missing_pin, |row| {
                row.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.))
                        .text_color(rgb(p.status.warn.color.rgb()))
                        .child(icon(I::WarningCircle, 16.))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(ui_text!("settings.models.role_row.model_2")),
                        )
                        .child(
                            mumo_button(
                                ("role-clear", role as usize),
                                ButtonVariant::Ghost,
                                ButtonSize::Default,
                                &p,
                            )
                            .child(ui_text!("settings.models.role_row.label"))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.assign_role(role, None, cx);
                                },
                            )),
                        ),
                )
            })
    }
}

fn unassigned_label(role: Role) -> &'static str {
    if role == Role::Snapshot {
        ui_text!("settings.models.unassigned_label.translation_model")
    } else {
        ui_text!("settings.models.unassigned_label.label")
    }
}
