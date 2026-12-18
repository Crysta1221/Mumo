use super::*;
use crate::typography::{TextRole, TextRoleExt};
use gpui_kit::StatefulInteractiveElement;

impl OnboardingView {
    pub(super) fn render_extra_fields(
        &self,
        ed: &OnboardingProviderEditor,
        busy: bool,
        include_identity: bool,
        include_key: bool,
        p: mumo_core::theme::ThemePalette,
        cx: &mut Context<Self>,
    ) -> (Div, Div) {
        let mut auth_fields = div().flex().flex_col().gap(px(14.));

        if include_identity {
            auth_fields = auth_fields
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(field_label(
                            ui_text!("settings.providers.fields.display_name"),
                            &p,
                        ))
                        .child(
                            self.validation
                                .decorate(
                                    input_shell(&p, Input::new(&ed.name_input)),
                                    &ed.name_input,
                                    &p,
                                )
                                .when(busy, |d| d.opacity(0.55)),
                        ),
                )
                .when(!ed.is_local_server(), |col| {
                    col.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label(ui_text!("settings.providers.form.url"), &p))
                            .child(
                                self.validation
                                    .decorate(
                                        input_shell(&p, Input::new(&ed.url_input)),
                                        &ed.url_input,
                                        &p,
                                    )
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                    )
                });
        }

        if include_key {
            auth_fields = auth_fields.child(self.render_key_input_field(ed, busy, &p, cx));
        }

        ed.options.render(
            auth_fields,
            busy,
            p,
            self.scheme,
            |this| this.editor.as_mut().map(|ed| &mut ed.options),
            cx,
        )
    }
    pub(super) fn render_key_input_field(
        &self,
        ed: &OnboardingProviderEditor,
        busy: bool,
        p: &mumo_core::theme::ThemePalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let label = if requires_api_key(ed.kind, ed.options.auth_mode) {
            ui_text!("settings.providers.form.api_key")
        } else {
            ui_text!("settings.providers.form.api_key_optional")
        };
        let guide = api_key_guide(ed.kind, &ed.preset_id);
        let weak_err = cx.entity().downgrade();

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when_some(guide, |col, guide| {
                col.child(render_api_key_guide(
                    "ob-provider",
                    guide,
                    ed.key_guide_open,
                    busy,
                    p,
                    cx.listener(|this, _, _, cx| {
                        if let Some(ed) = &mut this.editor {
                            ed.key_guide_open = !ed.key_guide_open;
                            cx.notify();
                        }
                    }),
                    move |msg, _, cx| {
                        let _ = weak_err.update(cx, |this, cx| this.show_error(msg, cx));
                    },
                ))
            })
            .child(field_label(label, p))
            .child(ed.key_input.render(
                "ob-provider-key-reveal",
                busy,
                self.validation.matches(ed.key_input.field()),
                p,
                cx,
            ))
    }

    pub(super) fn render_local_setup(
        &self,
        local: &LocalModelsState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut root = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .child(local.catalog_for_selection(self.selected_local_choice(), &p, window, cx));

        if local.page == LocalPage::Library && !local.installed.is_empty() {
            let mut installed_card = group_surface(&p);
            for (index, model) in local.installed.iter().enumerate() {
                let selected = self
                    .selected_local_repo()
                    .is_some_and(|repo| repo.eq_ignore_ascii_case(&model.repo));
                let model_id = model.id.clone();
                let label = SharedString::from(local_model_label(&model.file));
                installed_card = installed_card.child(
                    row_button(
                        SharedString::from(format!("ob-installed-{model_id}")),
                        gpui_kit::Hsla::transparent_black(),
                        rgb(p.foreground.rgb()).into(),
                        &p,
                        window,
                        cx,
                    )
                    .selected(selected)
                    .aria_toggled(selected.into())
                    .w_full()
                    .grouped_corners(index, local.installed.len())
                    .focus_visible(move |row| row.bg(rgba_alpha(p.ring, 0.18)))
                    .accessibility_label(label.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choose_installed_local(&model_id, cx);
                    }))
                    .child(
                        group_row(&p, index > 0)
                            .w_full()
                            .min_w_0()
                            .text_left()
                            .child(row_copy(label, None, &p))
                            .child(
                                div()
                                    .px(px(9.))
                                    .py(px(2.))
                                    .rounded_full()
                                    .bg(rgba_alpha(p.primary, 0.15))
                                    .text_color(rgb(p.primary.rgb()))
                                    .text_role(TextRole::CompactBadge)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(ui_text!(
                                        "settings.providers.local_models.installed_badge"
                                    )),
                            )
                            .child(
                                div()
                                    .w(px(18.))
                                    .flex_shrink_0()
                                    .text_color(rgb(p.primary.rgb()))
                                    .when(selected, |slot| slot.child(icon(I::Check, 18.))),
                            ),
                    ),
                );
            }
            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(field_label(
                        ui_text!("settings.providers.local_models.installed_title"),
                        &p,
                    ))
                    .child(installed_card),
            );
        }

        root.into_any_element()
    }
}
