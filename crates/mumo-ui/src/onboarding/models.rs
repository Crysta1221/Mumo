use crate::{
    components::model_picker::{ModelPicker, model_pickers},
    turn_config::roles::{Role, role_allows, role_pin, set_role_pin},
};

use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::storage::{SettingsFile, config::ModelSettings};

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{ButtonSize, ButtonVariant, ListPopoverList, mumo_button, reveal::reveal_lazy},
    providers::render_chatgpt_usage_banner,
    settings::{RoleUi, SettingsChange, parts},
    turn_config::Model,
};

use super::OnboardingView;

/// Fill missing roles without changing manual choices. Snapshot inherits Translate.
fn compute_role_assignments<'a>(
    models: &'a [Model],
    existing_roles: ModelSettings<'a>,
) -> impl Iterator<Item = (Role, Option<String>)> + 'a {
    [Role::Translate, Role::Talk, Role::Learn]
        .into_iter()
        .map(move |role| {
            let pinned = existing_roles.pin(role);
            let mut candidates = models.iter().filter(|model| role_allows(model, role));
            let selected = candidates
                .clone()
                .find(|model| Some(model.reference.as_str()) == pinned)
                .or_else(|| candidates.next());
            (role, selected.map(|model| model.reference.clone()))
        })
}

impl OnboardingView {
    pub(super) fn init_model_pickers(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [gpui_kit::Entity<ListPopoverList>; 4] {
        model_pickers(
            ui_text!("onboarding.models.search"),
            window,
            cx,
            Self::assign_role,
        )
    }

    pub(super) fn assign_role(
        &mut self,
        role: Role,
        reference: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let clear = reference.is_none();
        self.patch_settings(
            SettingsChange::Models,
            |settings| set_role_pin(settings, role, reference),
            cx,
        );
        if clear && role_pin(&self.store.snapshot(), role).is_none() {
            self.cleared_roles.insert(role);
        } else {
            self.cleared_roles.remove(&role);
        }
    }

    pub(super) fn ensure_default_role_models(&mut self, cx: &mut Context<Self>) {
        self.apply_auto_assign(true, cx);
    }

    /// Report whether assignments changed; the caller owns notifications.
    pub(super) fn save_default_roles(&self, preserve_cleared: bool) -> std::io::Result<bool> {
        let settings = self.store.snapshot();
        let Some(catalog) = &self.catalog else {
            return Ok(false);
        };
        let models = catalog.models.as_slice();
        if models.is_empty() {
            return Ok(false);
        }
        let existing_roles = settings.model_settings();
        let assignments: Vec<_> = compute_role_assignments(models, existing_roles)
            .filter(|(role, desired)| {
                !(preserve_cleared && self.cleared_roles.contains(role))
                    && existing_roles.pin(*role) != desired.as_deref()
            })
            .collect();
        if assignments.is_empty() {
            return Ok(false);
        }

        self.store.patch(|settings| {
            for (role, desired) in assignments {
                settings.set_role_pin(role, desired);
            }
        })?;
        Ok(true)
    }

    fn apply_auto_assign(&mut self, silent: bool, cx: &mut Context<Self>) {
        match self.save_default_roles(silent) {
            Ok(false) => return,
            Ok(true) => {}
            Err(err) => {
                self.show_error(
                    ui_fmt!("onboarding.providers.settings_save_failed", err = err),
                    cx,
                );
                return;
            }
        }
        cx.emit(super::OnboardingEvent::Changed(SettingsChange::Models));
        cx.notify();
        if !silent {
            self.cleared_roles.clear();
            self.show_status(ui_text!("onboarding.models.auto_assigned_status"), cx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_role_row(
        &self,
        role: Role,
        picker: &gpui_kit::Entity<ListPopoverList>,
        settings: &SettingsFile,
        models: &[Model],
        divider: bool,
        stack_controls: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let p = self.palette;
        let (control, _) = ModelPicker {
            role,
            picker,
            unassigned: role.unassigned_label(true),
            accessible: ui_fmt!("onboarding.models.role_accessible", role.onboarding_label()),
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
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(role.onboarding_label()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(17.))
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child(role.description()),
                            ),
                    )
                    .child(control),
            )
    }

    pub(super) fn render_models(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let settings = self.store.snapshot();
        let Some(catalog) = &self.catalog else {
            return self.catalog_loading();
        };
        let models = catalog.models.as_slice();
        let stack_controls = Role::should_stack_controls(window);

        if models.is_empty() {
            return parts::group_surface(&p)
                .child(parts::empty_note(ui_text!("onboarding.models.empty"), &p))
                .into_any_element();
        }

        let has_chat_model = Role::has_chat_model(models);
        let missing_role = [Role::Translate, Role::Talk, Role::Learn]
            .into_iter()
            .any(|role| {
                role_pin(&settings, role).is_none() && models.iter().any(|m| role_allows(m, role))
            });
        let show_chatgpt_usage = catalog.has_chatgpt_oauth;

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(2.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.foreground.rgb()))
                            .child(ui_text!("onboarding.models.header")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(ui_text!("onboarding.models.preselected_hint")),
                    ),
            )
            .when(missing_role, |row| {
                row.child(
                    mumo_button(
                        "ob-models-auto-assign",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        &p,
                    )
                    .child(icon(I::Sparkle, 14.))
                    .child(ui_text!("onboarding.models.auto_assign"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.apply_auto_assign(false, cx);
                    })),
                )
            });

        // Primary translation model displayed first so users can review and click Next immediately.
        let translate_card = parts::group_surface(&p).child(self.render_role_row(
            Role::Translate,
            &self.model_pickers[0],
            &settings,
            models,
            false,
            stack_controls,
            cx,
        ));

        let overrides_open = self.models_overrides_open;
        let weak = cx.entity().downgrade();
        let overrides_body =
            reveal_lazy("ob-models-overrides", overrides_open, move |window, cx| {
                weak.update(cx, |this, cx| {
                    let settings = this.store.snapshot();
                    let Some(catalog) = &this.catalog else {
                        return this.catalog_loading();
                    };
                    let stack_controls = Role::should_stack_controls(window);
                    let mut card = parts::group_surface(&this.palette);
                    for (offset, role) in Role::OVERRIDE_ROLES.into_iter().enumerate() {
                        card = card.child(this.render_role_row(
                            role,
                            &this.model_pickers[offset + 1],
                            &settings,
                            &catalog.models,
                            offset > 0,
                            stack_controls,
                            cx,
                        ));
                    }
                    card.into_any_element()
                })
                .unwrap_or_else(|_| div().into_any_element())
            });

        let mut root = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .child(header)
            .child(translate_card);

        if !has_chat_model {
            root = root.child(Role::translation_only_banner(
                ui_text!("onboarding.models.translation_only_notice"),
                &p,
            ));
        }

        if show_chatgpt_usage {
            let weak_err = cx.entity().downgrade();
            root = root.child(render_chatgpt_usage_banner(
                "ob-models",
                false,
                &p,
                move |msg, _, cx| {
                    let _ = weak_err.update(cx, |this, cx| this.show_error(msg, cx));
                },
            ));
        }

        root = root.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .items_start()
                .child(
                    mumo_button(
                        "ob-models-overrides-toggle",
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
                    .child(ui_text!("onboarding.models.customize_roles"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.models_overrides_open = !this.models_overrides_open;
                        cx.notify();
                    })),
                )
                .child(div().w_full().child(overrides_body)),
        );

        root.into_any_element()
    }
}

#[cfg(test)]
mod tests;
