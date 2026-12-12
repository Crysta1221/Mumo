use std::collections::HashMap;

use gpui_kit::{
    Anchor, AnyElement, AppContext as _, Context, FontWeight, IntoElement, ParentElement, Styled,
    Window, div, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::storage::{Mode, SettingsFile};
use serde_json::{Value, json};

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, ListPopoverList, ListPopoverSelected, PopoverItem, list_popover,
        mumo_button, with_tooltip,
    },
    motion::hover_strong_bg,
    settings::{SettingsChange, parts},
    turn_config::{Model, load_models},
};

use super::OnboardingView;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OnboardingRole {
    Translate,
    Talk,
    Learn,
    Snapshot,
}

impl OnboardingRole {
    pub(super) const ALL: [Self; 4] = [Self::Translate, Self::Talk, Self::Learn, Self::Snapshot];

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Translate => "translate",
            Self::Talk => "talk",
            Self::Learn => "learn",
            Self::Snapshot => "snapshot",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Translate => "翻訳",
            Self::Talk => "会話",
            Self::Learn => "学習",
            Self::Snapshot => "スナップショット",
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

pub(super) fn role_pin(settings: &SettingsFile, role: OnboardingRole) -> Option<&str> {
    settings
        .extra
        .get("roleModels")
        .and_then(|roles| roles.get(role.key()))
        .and_then(Value::as_str)
        .filter(|pin| !pin.is_empty())
}

fn role_allows(model: &Model, role: OnboardingRole) -> bool {
    role.mode().is_none_or(|mode| model.usable_in(mode))
}

fn unassigned_label(role: OnboardingRole) -> &'static str {
    if role == OnboardingRole::Snapshot {
        "翻訳モデルを使用"
    } else {
        "割り当てなし"
    }
}

fn role_choices(models: &[Model], role: OnboardingRole) -> Vec<PopoverItem> {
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
        groups[index].push(option);
    }
    std::iter::once(PopoverItem::new("", unassigned_label(role)))
        .chain(groups.into_iter().flatten())
        .collect()
}

impl OnboardingView {
    pub(super) fn init_model_pickers(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [gpui_kit::Entity<ListPopoverList>; 4] {
        OnboardingRole::ALL.map(|role| {
            let picker = cx.new(|cx| {
                let mut list = ListPopoverList::new("モデルを検索", true, window, cx);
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
        })
    }

    pub(super) fn assign_role(
        &mut self,
        role: OnboardingRole,
        reference: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.patch_settings(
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

    pub(super) fn auto_assign_roles(&mut self, silent: bool, cx: &mut Context<Self>) {
        let settings = self.store.snapshot();
        let models = load_models(&self.paths, &settings);
        if models.is_empty() {
            return;
        }
        let first_any = models[0].reference.clone();
        let talk_models: Vec<&Model> = models
            .iter()
            .filter(|m| role_allows(m, OnboardingRole::Talk))
            .collect();
        let first_talk = talk_models
            .first()
            .map(|m| m.reference.clone())
            .unwrap_or_else(|| first_any.clone());
        let second_talk = talk_models
            .get(1)
            .or_else(|| talk_models.first())
            .map(|m| m.reference.clone())
            .unwrap_or_else(|| first_talk.clone());

        self.patch_settings(
            SettingsChange::Models,
            |settings| {
                let roles = settings
                    .extra
                    .entry("roleModels".into())
                    .or_insert_with(|| json!({}));
                if let Some(roles) = roles.as_object_mut() {
                    roles.insert("translate".into(), json!(first_any));
                    roles.insert("talk".into(), json!(first_talk));
                    roles.insert("learn".into(), json!(second_talk));
                }
            },
            cx,
        );
        if !silent {
            self.show_status("モデルを割り当てました", cx);
        }
    }

    pub(super) fn render_models(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let settings = self.store.snapshot();
        let models = load_models(&self.paths, &settings);
        let stack_controls = window.viewport_size().width < px(640.);
        let hovered = hover_strong_bg(&p);

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(2.))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.foreground.rgb()))
                    .child("モデル割り当て"),
            )
            .when(!models.is_empty(), |row| {
                row.child(
                    mumo_button(
                        "ob-models-auto-assign",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        &p,
                    )
                    .child(icon(I::Sparkle, 14.))
                    .child("自動割り当て")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.auto_assign_roles(false, cx);
                    })),
                )
            });

        let rows = parts::group_surface(&p).children(
            OnboardingRole::ALL
                .into_iter()
                .zip(&self.model_pickers)
                .enumerate()
                .map(|(index, (role, picker))| {
                    let pinned = role_pin(&settings, role);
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
                    let selected =
                        Some(chosen.map_or_else(String::new, |model| model.reference.clone()));
                    picker.update(cx, |list, cx| {
                        list.sync(role_choices(&models, role), selected, None, p, cx)
                    });
                    let logo = chosen.map(|model| (model.target.provider_id.clone(), model.kind));
                    let disabled = eligible_count == 0;

                    let control: AnyElement = if disabled {
                        mumo_button(
                            ("ob-role-empty", role as usize),
                            ButtonVariant::Outline,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(true)
                        .when_else(stack_controls, |b| b.w_full(), |b| b.w(px(256.)))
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
                            ("ob-role-picker", role as usize),
                            picker,
                            Anchor::TopRight,
                            move |open, _, _| {
                                let tooltip = label.clone();
                                let button = mumo_button(
                                    ("ob-role-trigger", role as usize),
                                    ButtonVariant::Outline,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .when_else(stack_controls, |b| b.w_full(), |b| b.w(px(256.)))
                                .gap(px(8.))
                                .justify_start()
                                .font_weight(FontWeight::NORMAL)
                                .when(open, |b| b.bg(hovered))
                                .accessibility_label(format!("{}のモデル", role.label()))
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
                                with_tooltip(button, ("ob-role-tip", role as usize), tooltip, &p)
                                    .into_any_element()
                            },
                        )
                        .into_any_element()
                    };

                    parts::group_row(&p, index > 0)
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
                }),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .w_full()
            .child(header)
            .child(rows)
            .into_any_element()
    }
}
