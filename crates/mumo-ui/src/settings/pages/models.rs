use crate::components::{
    ListPopoverList, ListPopoverSelected, PopoverItem, list_popover, reveal::reveal_lazy,
};
use crate::settings::*;
use crate::turn_config::{Model, load_models};
use gpui_kit::Anchor;
use mumo_core::storage::Mode;
use std::collections::HashMap;

/// The four roles a model can be pinned to, mirroring `roleModels` in settings.json.
/// Talk and Learn reject translation-only models through `Model::usable_in`; the
/// Snapshot role accepts every model and falls back to the translate role.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::settings) enum Role {
    Translate,
    Talk,
    Learn,
    Snapshot,
}

impl Role {
    fn key(self) -> &'static str {
        match self {
            Self::Translate => "translate",
            Self::Talk => "talk",
            Self::Learn => "learn",
            Self::Snapshot => "snapshot",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Translate => ui_text!("common.translate"),
            Self::Talk => ui_text!("settings.models.chat"),
            Self::Learn => ui_text!("common.learn"),
            Self::Snapshot => ui_text!("common.snapshot"),
        }
    }

    fn mode(self) -> Option<Mode> {
        match self {
            Self::Translate => Some(Mode::Translate),
            Self::Talk => Some(Mode::Talk),
            Self::Learn => Some(Mode::Learn),
            Self::Snapshot => None,
        }
    }
}

const ROLES: [Role; 4] = [Role::Translate, Role::Talk, Role::Learn, Role::Snapshot];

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
        self.model_pickers = Some(ROLES.map(|role| {
            let picker = cx.new(|cx| {
                let mut list =
                    ListPopoverList::new(ui_text!("settings.models.model"), true, window, cx);
                list.set_width(288.);
                list
            });
            cx.subscribe_in(&picker, window, move |this, _, event, _, cx| {
                if let ListPopoverSelected::Item(reference) = event {
                    this.assign_role(role, (!reference.is_empty()).then(|| reference.clone()), cx);
                }
            })
            .detach();
            picker
        }));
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
            |settings| {
                let roles = settings
                    .extra
                    .entry("roleModels".into())
                    .or_insert_with(|| json!({}));
                if let Some(roles) = roles.as_object_mut() {
                    match reference {
                        Some(reference) => {
                            roles.insert(role.key().into(), json!(reference));
                        }
                        None => {
                            roles.remove(role.key());
                        }
                    }
                }
            },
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
        let hovered = crate::motion::hover_strong_bg(&p);
        let pinned = role_pin(settings, role);
        let chosen = pinned.and_then(|pin| {
            models
                .iter()
                .find(|model| model.reference == pin && role_allows(model, role))
        });
        let eligible_count = models.iter().filter(|m| role_allows(m, role)).count();
        let label = chosen.map_or_else(
            || unassigned_label(role).to_owned(),
            |model| model.name.clone(),
        );
        let selected = Some(chosen.map_or_else(String::new, |model| model.reference.clone()));
        picker.update(cx, |list, cx| {
            list.sync(role_choices(models, role), selected, None, p, cx)
        });
        let logo = chosen.map(|model| (model.target.provider_id.clone(), model.kind));
        let control: AnyElement = if eligible_count == 0 {
            mumo_button(
                ("role-empty", role as usize),
                ButtonVariant::Outline,
                ButtonSize::Default,
                &p,
            )
            .disabled(true)
            .when_else(
                stack_controls,
                |button| button.w_full(),
                |button| button.w(px(256.)),
            )
            .gap(px(8.))
            .justify_start()
            .font_weight(FontWeight::NORMAL)
            .child(icon(I::Sparkle, 16.))
            .child(div().min_w_0().flex_1().truncate().child(label))
            .child(
                div()
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(icon(I::CaretUpDown, 16.)),
            )
            .into_any_element()
        } else {
            list_popover(
                ("role-picker", role as usize),
                picker,
                Anchor::TopRight,
                move |open, _, _| {
                    let tooltip = label.clone();
                    let button = mumo_button(
                        ("role-trigger", role as usize),
                        ButtonVariant::Outline,
                        ButtonSize::Default,
                        &p,
                    )
                    .when_else(
                        stack_controls,
                        |button| button.w_full(),
                        |button| button.w(px(256.)),
                    )
                    .gap(px(8.))
                    .justify_start()
                    .font_weight(FontWeight::NORMAL)
                    .when(open, |button| button.bg(hovered))
                    .accessibility_label(ui_fmt!("settings.models.role_row.model", role.label()))
                    .child(match &logo {
                        Some((id, kind)) => parts::provider_logo(id, *kind, 16., &p),
                        None => icon(I::Sparkle, 16.).into_any_element(),
                    })
                    .child(div().min_w_0().flex_1().truncate().child(label.clone()))
                    .child(
                        div()
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(icon(I::CaretUpDown, 16.)),
                    );
                    with_tooltip(button, ("role-tooltip", role as usize), tooltip, &p)
                        .into_any_element()
                },
            )
            .into_any_element()
        };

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
                    .child(div().font_weight(FontWeight::MEDIUM).child(role.label()))
                    .child(control),
            )
            .when(pinned.is_some() && chosen.is_none(), |row| {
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

fn role_pin(settings: &SettingsFile, role: Role) -> Option<&str> {
    settings
        .extra
        .get("roleModels")
        .and_then(|roles| roles.get(role.key()))
        .and_then(Value::as_str)
        .filter(|pin| !pin.is_empty())
}

fn role_allows(model: &Model, role: Role) -> bool {
    role.mode().is_none_or(|mode| model.usable_in(mode))
}

fn unassigned_label(role: Role) -> &'static str {
    if role == Role::Snapshot {
        ui_text!("settings.models.unassigned_label.translation_model")
    } else {
        ui_text!("settings.models.unassigned_label.label")
    }
}

fn role_choices(models: &[Model], role: Role) -> Vec<PopoverItem> {
    let mut groups = Vec::<Vec<PopoverItem>>::new();
    let mut indexes = HashMap::new();
    for model in models.iter().filter(|model| role_allows(model, role)) {
        let index = *indexes.entry(&model.target.provider_id).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        let mut option =
            PopoverItem::new(&model.reference, &model.name).with_group(&model.provider_name);
        option.keywords = format!("{} {}", model.raw_model_id, model.provider_name);
        if model.target.translation_only {
            option = option.with_badge(ui_text!("common.translation_only"));
        }
        groups[index].push(option);
    }
    std::iter::once(PopoverItem::new("", unassigned_label(role)))
        .chain(groups.into_iter().flatten())
        .collect()
}
