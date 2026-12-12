use std::collections::{BTreeMap, HashMap};

use gpui_kit::{
    Anchor, AnyElement, AppContext as _, Context, FontWeight, IntoElement, ParentElement, Styled,
    Window, div, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::storage::{Mode, SettingsFile};
use serde_json::{Map, Value, json};

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, ListPopoverList, ListPopoverSelected, PopoverItem, list_popover,
        mumo_button, reveal::reveal_lazy, with_tooltip,
    },
    motion::{hover_strong_bg, rgba_alpha},
    settings::{SettingsChange, has_chatgpt_oauth_provider, parts, render_chatgpt_usage_banner},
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
            Self::Translate => ui_text!("onboarding.models.role.translate"),
            Self::Talk => ui_text!("onboarding.models.role.talk"),
            Self::Learn => ui_text!("onboarding.models.role.learn"),
            Self::Snapshot => ui_text!("onboarding.models.role.snapshot"),
        }
    }

    pub(super) fn description(self) -> &'static str {
        match self {
            Self::Translate => ui_text!("onboarding.models.description.translate"),
            Self::Talk => ui_text!("onboarding.models.description.talk"),
            Self::Learn => ui_text!("onboarding.models.description.learn"),
            Self::Snapshot => ui_text!("onboarding.models.description.snapshot"),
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

pub(super) fn role_allows(model: &Model, role: OnboardingRole) -> bool {
    role.mode().is_none_or(|mode| model.usable_in(mode))
}

fn unassigned_label(role: OnboardingRole) -> &'static str {
    if role == OnboardingRole::Snapshot {
        ui_text!("onboarding.models.use_translate")
    } else {
        ui_text!("onboarding.models.unassigned")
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
        if model.target.translation_only {
            option = option.with_badge(ui_text!("common.translation_only"));
        }
        groups[index].push(option);
    }
    std::iter::once(PopoverItem::new("", unassigned_label(role)))
        .chain(groups.into_iter().flatten())
        .collect()
}

/// Fill missing roles without changing manual choices. Snapshot inherits Translate.
fn compute_role_assignments(
    models: &[Model],
    existing_roles: &Map<String, Value>,
) -> BTreeMap<&'static str, Option<String>> {
    [
        OnboardingRole::Translate,
        OnboardingRole::Talk,
        OnboardingRole::Learn,
    ]
    .into_iter()
    .map(|role| {
        let pinned = existing_roles.get(role.key()).and_then(Value::as_str);
        let mut candidates = models.iter().filter(|model| role_allows(model, role));
        let selected = candidates
            .clone()
            .find(|model| Some(model.reference.as_str()) == pinned)
            .or_else(|| candidates.next());
        (role.key(), selected.map(|model| model.reference.clone()))
    })
    .collect()
}

impl OnboardingView {
    pub(super) fn init_model_pickers(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [gpui_kit::Entity<ListPopoverList>; 4] {
        OnboardingRole::ALL.map(|role| {
            let picker = cx.new(|cx| {
                let mut list =
                    ListPopoverList::new(ui_text!("onboarding.models.search"), true, window, cx);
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
        let clear = reference.is_none();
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
        if clear && role_pin(&self.store.snapshot(), role).is_none() {
            self.cleared_roles.insert(role.key());
        } else {
            self.cleared_roles.remove(role.key());
        }
    }

    pub(super) fn ensure_default_role_models(&mut self, cx: &mut Context<Self>) {
        self.apply_auto_assign(true, cx);
    }

    fn apply_auto_assign(&mut self, silent: bool, cx: &mut Context<Self>) {
        let settings = self.store.snapshot();
        let models = load_models(&self.paths, &settings);
        if models.is_empty() {
            return;
        }
        let existing_roles = settings
            .extra
            .get("roleModels")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut assignments = compute_role_assignments(&models, &existing_roles);
        assignments.retain(|key, desired| {
            !(silent && self.cleared_roles.contains(*key))
                && existing_roles.get(*key).and_then(Value::as_str) != desired.as_deref()
        });
        if assignments.is_empty() {
            return;
        }

        if let Err(err) = self.store.patch(|settings| {
            let roles = settings
                .extra
                .entry("roleModels".into())
                .or_insert_with(|| json!({}));
            if let Some(roles) = roles.as_object_mut() {
                for (key, desired) in assignments {
                    match desired {
                        Some(reference) => {
                            roles.insert(key.into(), json!(reference));
                        }
                        None => {
                            roles.remove(key);
                        }
                    }
                }
            }
        }) {
            self.show_error(
                ui_fmt!("onboarding.providers.settings_save_failed", err = err),
                cx,
            );
            return;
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
        role: OnboardingRole,
        picker: &gpui_kit::Entity<ListPopoverList>,
        settings: &SettingsFile,
        models: &[Model],
        divider: bool,
        stack_controls: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let p = self.palette;
        let hovered = hover_strong_bg(&p);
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
                    .accessibility_label(ui_fmt!("onboarding.models.role_accessible", role.label()))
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
                            .child(div().font_weight(FontWeight::MEDIUM).child(role.label()))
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
        let models = load_models(&self.paths, &settings);
        let stack_controls = window.viewport_size().width < px(640.);

        if models.is_empty() {
            return parts::group_surface(&p)
                .child(parts::empty_note(ui_text!("onboarding.models.empty"), &p))
                .into_any_element();
        }

        let has_chat_model = models.iter().any(|m| role_allows(m, OnboardingRole::Talk));
        let missing_role = [
            OnboardingRole::Translate,
            OnboardingRole::Talk,
            OnboardingRole::Learn,
        ]
        .into_iter()
        .any(|role| {
            role_pin(&settings, role).is_none() && models.iter().any(|m| role_allows(m, role))
        });
        let show_chatgpt_usage = has_chatgpt_oauth_provider(&self.paths);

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
            OnboardingRole::Translate,
            &self.model_pickers[0],
            &settings,
            &models,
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
                    let models = load_models(&this.paths, &settings);
                    let stack_controls = window.viewport_size().width < px(640.);
                    let mut card = parts::group_surface(&this.palette);
                    for (offset, role) in [
                        OnboardingRole::Talk,
                        OnboardingRole::Learn,
                        OnboardingRole::Snapshot,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        card = card.child(this.render_role_row(
                            role,
                            &this.model_pickers[offset + 1],
                            &settings,
                            &models,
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
                            .child(ui_text!("onboarding.models.translation_only_notice")),
                    ),
            );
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
mod tests {
    use super::*;
    use mumo_core::byok::{ProviderTarget, types::ProviderKind};

    fn make_model(provider: &str, id: &str, translation_only: bool) -> Model {
        Model {
            reference: format!("{provider}:{id}"),
            name: id.to_owned(),
            provider_name: provider.to_owned(),
            kind: ProviderKind::ManagedLocal,
            raw_model_id: id.to_owned(),
            target: ProviderTarget {
                provider_id: provider.to_owned(),
                kind: ProviderKind::ManagedLocal,
                base_url: String::new(),
                model: id.to_owned(),
                auth_mode: Default::default(),
                auth_header_name: None,
                auth_header_prefix: None,
                custom_headers: Vec::new(),
                query_params: Vec::new(),
                translation_only,
            },
            local_profile: None,
            supports_image: false,
            supports_pdf: false,
        }
    }

    #[test]
    fn translation_only_model_is_never_assigned_to_talk_or_learn() {
        let models = vec![make_model("mumo-local", "plamo-3-translate-0.8b", true)];
        let existing = Map::new();
        let assigned = compute_role_assignments(&models, &existing);

        assert_eq!(
            assigned.get("translate").and_then(|v| v.as_deref()),
            Some("mumo-local:plamo-3-translate-0.8b")
        );
        assert_eq!(assigned.get("talk").and_then(|v| v.as_deref()), None);
        assert_eq!(assigned.get("learn").and_then(|v| v.as_deref()), None);
    }

    #[test]
    fn preserves_existing_manual_selections_when_not_overwriting() {
        let models = vec![
            make_model("gemini", "gemini-2.5-flash", false),
            make_model("chatgpt-oauth", "gpt-5.4", false),
        ];
        let mut existing = Map::new();
        existing.insert("translate".into(), json!("chatgpt-oauth:gpt-5.4"));
        existing.insert("talk".into(), json!("chatgpt-oauth:gpt-5.4"));

        let assigned = compute_role_assignments(&models, &existing);
        assert_eq!(
            assigned.get("translate").and_then(|v| v.as_deref()),
            Some("chatgpt-oauth:gpt-5.4")
        );
        assert_eq!(
            assigned.get("talk").and_then(|v| v.as_deref()),
            Some("chatgpt-oauth:gpt-5.4")
        );
        assert_eq!(
            assigned.get("learn").and_then(|v| v.as_deref()),
            Some("gemini:gemini-2.5-flash")
        );
    }

    #[test]
    fn strips_invalid_translation_only_pin_from_talk_and_learn() {
        let models = vec![make_model("mumo-local", "plamo-3-translate-0.8b", true)];
        let mut existing = Map::new();
        existing.insert(
            "translate".into(),
            json!("mumo-local:plamo-3-translate-0.8b"),
        );
        existing.insert("talk".into(), json!("mumo-local:plamo-3-translate-0.8b"));
        existing.insert("learn".into(), json!("mumo-local:plamo-3-translate-0.8b"));

        let assigned = compute_role_assignments(&models, &existing);
        assert_eq!(
            assigned.get("translate").and_then(|v| v.as_deref()),
            Some("mumo-local:plamo-3-translate-0.8b")
        );
        assert_eq!(assigned.get("talk").and_then(|v| v.as_deref()), None);
        assert_eq!(assigned.get("learn").and_then(|v| v.as_deref()), None);
    }
}
