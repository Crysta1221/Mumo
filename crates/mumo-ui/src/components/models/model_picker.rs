use crate::components::button::ButtonLabelExt as _;
use crate::components::{
    ButtonSize, ButtonVariant, ListPopoverList, ListPopoverSelected, PopoverItem, list_popover,
    mumo_button, with_tooltip,
};
use crate::{
    assets::{PhosphorIcon as I, icon},
    motion::hover_strong_bg,
    settings::parts,
    turn_config::{
        Model,
        roles::{Role, role_allows, role_pin},
    },
};
use gpui_kit::{
    Anchor, AnyElement, AppContext as _, Context, Entity, FontWeight, IntoElement, ParentElement,
    Styled, Window, div, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{storage::SettingsFile, theme::ThemePalette};
use std::collections::HashMap;

pub(crate) fn model_pickers<V: 'static>(
    search: &'static str,
    window: &mut Window,
    cx: &mut Context<V>,
    assign: fn(&mut V, Role, Option<String>, &mut Context<V>),
) -> [Entity<ListPopoverList>; 4] {
    Role::ALL.map(|role| {
        let picker = cx.new(|cx| {
            let mut list = ListPopoverList::new(search, true, window, cx);
            list.set_width(288.);
            list
        });
        cx.subscribe_in(&picker, window, move |this, _, event, _, cx| {
            if let ListPopoverSelected::Item(reference) = event {
                assign(
                    this,
                    role,
                    (!reference.is_empty()).then(|| reference.clone()),
                    cx,
                );
            }
        })
        .detach();
        picker
    })
}

pub(crate) struct ModelPicker<'a> {
    pub role: Role,
    pub picker: &'a Entity<ListPopoverList>,
    pub unassigned: &'static str,
    pub accessible: String,
    pub stack_controls: bool,
}
impl ModelPicker<'_> {
    pub fn render<V: 'static>(
        self,
        settings: &SettingsFile,
        models: &[Model],
        p: ThemePalette,
        cx: &mut Context<V>,
    ) -> (AnyElement, bool) {
        let Self {
            role,
            picker,
            unassigned,
            accessible,
            stack_controls,
        } = self;
        let hovered = hover_strong_bg(&p);
        let pinned = role_pin(settings, role);
        let chosen = pinned.and_then(|pin| {
            models
                .iter()
                .find(|model| model.reference == pin && role_allows(model, role))
        });
        let eligible_count = models.iter().filter(|m| role_allows(m, role)).count();
        let label = chosen.map_or_else(|| unassigned.to_owned(), |model| model.name.clone());
        let selected = Some(chosen.map_or_else(String::new, |model| model.reference.clone()));
        picker.update(cx, |list, cx| {
            list.sync(
                role_choices(models, role, unassigned),
                selected,
                None,
                p,
                cx,
            )
        });
        let logo = chosen.map(|model| (model.target.provider_id.clone(), model.kind));
        let disabled = eligible_count == 0;

        let control: AnyElement = if disabled {
            mumo_button(
                ("role-empty", role as usize),
                ButtonVariant::Outline,
                ButtonSize::Default,
                &p,
            )
            .accessibility_label(label.clone())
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
                ("role-picker", role as usize),
                picker,
                Anchor::TopRight,
                move |open, focus| {
                    let tooltip = label.clone();
                    let button = mumo_button(
                        ("role-trigger", role as usize),
                        ButtonVariant::Outline,
                        ButtonSize::Default,
                        &p,
                    )
                    .when_else(stack_controls, |b| b.w_full(), |b| b.w(px(256.)))
                    .gap(px(8.))
                    .justify_start()
                    .font_weight(FontWeight::NORMAL)
                    .popover_trigger(open, focus)
                    .when(open, |b| b.bg(hovered))
                    .accessibility_label(accessible.clone())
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
                    with_tooltip(button, ("role-tip", role as usize), tooltip, &p)
                        .into_any_element()
                },
            )
            .into_any_element()
        };

        (control, pinned.is_some() && chosen.is_none())
    }
}
fn role_choices(models: &[Model], role: Role, unassigned: &'static str) -> Vec<PopoverItem> {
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
    std::iter::once(PopoverItem::new("", unassigned))
        .chain(groups.into_iter().flatten())
        .collect()
}
