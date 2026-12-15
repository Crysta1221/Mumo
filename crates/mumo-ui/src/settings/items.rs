use super::{SettingsChange, SettingsSection, SettingsView, parts};
use crate::components::{SelectOption, SelectSize, mumo_select, mumo_switch};
use crate::motion::rgba_alpha;
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, px};
use mumo_core::storage::SettingsFile;

pub(super) struct SettingChoice {
    pub value: &'static str,
    pub label: fn() -> &'static str,
    pub description: fn() -> &'static str,
}

pub(super) enum SettingControl {
    Toggle {
        read: fn(&SettingsFile) -> bool,
        write: fn(&mut SettingsFile, bool),
    },
    Choice {
        choices: &'static [SettingChoice],
        read: fn(&SettingsFile) -> &'static str,
        write: fn(&mut SettingsFile, &str),
    },
    DynamicChoice {
        choices: fn() -> Vec<SelectOption>,
        read: fn(&SettingsFile) -> &'static str,
        write: fn(&mut SettingsFile, &str),
    },
}

pub(super) struct SettingItem {
    pub id: &'static str,
    pub section: SettingsSection,
    pub label: fn() -> &'static str,
    pub description: fn() -> &'static str,
    pub control: SettingControl,
    pub change: SettingsChange,
}

impl SettingItem {
    pub(super) fn matches(&self, words: &[&str]) -> bool {
        let choices = match self.control {
            SettingControl::Toggle { .. } | SettingControl::DynamicChoice { .. } => &[][..],
            SettingControl::Choice { choices, .. } => choices,
        };
        let label = (self.label)();
        let description = (self.description)();
        let labels = [self.id, self.section.label(), label, description];
        let dynamic_choices = std::cell::OnceCell::new();
        words.iter().all(|word| {
            labels
                .iter()
                .copied()
                .chain(
                    choices
                        .iter()
                        .flat_map(|item| [(item.label)(), (item.description)()]),
                )
                .any(|label| label.to_lowercase().contains(word))
                || matches!(self.control, SettingControl::DynamicChoice { choices, .. }
                if dynamic_choices.get_or_init(choices).iter().any(|option| {
                    option.value.to_lowercase().contains(word)
                        || option.label.to_lowercase().contains(word)
                }))
        })
    }

    pub(super) fn render(
        &'static self,
        view: &SettingsView,
        settings: &SettingsFile,
        index: usize,
        count: usize,
        cx: &mut Context<SettingsView>,
    ) -> AnyElement {
        let palette = view.palette;
        let item_label = (self.label)();
        let item_description = (self.description)();
        let (description, control) = match self.control {
            SettingControl::Toggle { read, write } => (
                item_description,
                mumo_switch(self.id, read(settings), &palette, view.scheme)
                    .accessibility_label(item_label)
                    .on_toggle(cx.listener(move |view, &checked, _, cx| {
                        view.change(self.change, |settings| write(settings, checked), cx);
                    }))
                    .into_any_element(),
            ),
            SettingControl::Choice {
                choices,
                read,
                write,
            } => {
                let value = read(settings);
                let description = choices
                    .iter()
                    .find(|item| item.value == value)
                    .map_or(item_description, |item| (item.description)());
                (
                    description,
                    mumo_select(
                        self.id,
                        choices
                            .iter()
                            .map(|choice| SelectOption::new(choice.value, (choice.label)()))
                            .collect(),
                        value,
                        &palette,
                        view.scheme,
                    )
                    .size(SelectSize::Sm)
                    .min_w(132.)
                    .accessibility_label(item_label)
                    .on_change(cx.listener(move |view, value: &String, _, cx| {
                        view.change(self.change, |settings| write(settings, value), cx);
                    }))
                    .into_any_element(),
                )
            }
            SettingControl::DynamicChoice {
                choices,
                read,
                write,
            } => {
                let value = read(settings);
                (
                    item_description,
                    mumo_select(self.id, choices(), value, &palette, view.scheme)
                        .size(SelectSize::Sm)
                        .min_w(132.)
                        .accessibility_label(item_label)
                        .on_change(cx.listener(move |view, value: &String, _, cx| {
                            view.change(self.change, |settings| write(settings, value), cx);
                        }))
                        .into_any_element(),
                )
            }
        };
        let mut row = parts::group_row(&palette, index != 0).gap(px(12.));
        if view.search_item == Some(self.id) {
            use crate::components::grouped_card::GroupedCardRow;
            row = row
                .grouped_corners(index, count)
                .bg(rgba_alpha(palette.accent, 0.75));
        }
        row.child(parts::row_copy(item_label, Some(description), &palette))
            .child(control)
            .into_any_element()
    }
}
