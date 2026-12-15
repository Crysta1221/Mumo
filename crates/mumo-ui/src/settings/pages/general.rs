use super::about;
use crate::components::SelectOption;
use crate::settings::{
    SettingsChange, SettingsSection, SettingsView, empty_headline_animation_enabled, flag,
    items::{SettingChoice, SettingControl, SettingItem},
    parts,
};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement};
use mumo_core::storage::SettingsFile;
use serde_json::json;

pub(in crate::settings) static GENERAL_ITEMS: [SettingItem; 6] = [
    SettingItem {
        id: "uiLocale",
        section: SettingsSection::General,
        label: || ui_text!("settings.general.ui_language.label"),
        description: || ui_text!("settings.general.ui_language.description"),
        change: SettingsChange::General,
        control: SettingControl::DynamicChoice {
            choices: || {
                crate::i18n::locales()
                    .iter()
                    .map(|locale| SelectOption::new(locale.id, locale.name))
                    .collect()
            },
            read: crate::i18n::locale_from_settings,
            write: |settings, value| {
                settings.extra.insert("uiLocale".into(), json!(value));
                crate::i18n::set_locale(value);
            },
        },
    },
    SettingItem {
        id: "emptyHeadlineAnimation",
        section: SettingsSection::General,
        label: || ui_text!("settings.general.empty_headline_animation.label"),
        description: || ui_text!("settings.general.empty_headline_animation.description"),
        change: SettingsChange::General,
        control: SettingControl::Toggle {
            read: empty_headline_animation_enabled,
            write: |settings, value| {
                settings
                    .extra
                    .insert("emptyHeadlineAnimation".into(), json!(value));
            },
        },
    },
    SettingItem {
        id: "enterToSend",
        section: SettingsSection::General,
        label: || ui_text!("settings.general.enter_behavior.label"),
        description: || "",
        change: SettingsChange::General,
        control: SettingControl::Choice {
            choices: &[
                SettingChoice {
                    value: "send",
                    label: || ui_text!("settings.general.enter_behavior.send"),
                    description: || ui_text!("settings.general.enter_behavior.send_hint"),
                },
                SettingChoice {
                    value: "newline",
                    label: || ui_text!("settings.general.enter_behavior.newline"),
                    description: || ui_text!("settings.general.enter_behavior.newline_hint"),
                },
            ],
            read: |settings| {
                if settings.enter_to_send {
                    "send"
                } else {
                    "newline"
                }
            },
            write: |settings, value| settings.enter_to_send = value == "send",
        },
    },
    SettingItem {
        id: "autoCopy",
        section: SettingsSection::General,
        label: || ui_text!("settings.general.auto_copy.label"),
        description: || ui_text!("settings.general.auto_copy.description"),
        change: SettingsChange::General,
        control: SettingControl::Toggle {
            read: SettingsFile::auto_copy,
            write: SettingsFile::set_auto_copy,
        },
    },
    SettingItem {
        id: "minimizeToTray",
        section: SettingsSection::General,
        label: || ui_text!("settings.general.minimize_to_tray.label"),
        description: || ui_text!("settings.general.minimize_to_tray.description"),
        change: SettingsChange::General,
        control: SettingControl::Toggle {
            read: |settings| flag(settings, "minimizeToTray"),
            write: |settings, value| {
                settings.extra.insert("minimizeToTray".into(), json!(value));
            },
        },
    },
    SettingItem {
        id: "autoCheckUpdates",
        section: SettingsSection::General,
        label: || ui_text!("settings.general.auto_check_updates"),
        description: || ui_text!("settings.general.auto_check_updates_description"),
        change: SettingsChange::General,
        control: SettingControl::Toggle {
            read: about::auto_check_enabled,
            write: |settings, value| {
                settings
                    .extra
                    .insert("autoCheckUpdates".into(), json!(value));
            },
        },
    },
];

impl SettingsView {
    pub(in crate::settings) fn general(
        &self,
        settings: &SettingsFile,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        parts::group_surface(&self.palette)
            .children(
                GENERAL_ITEMS.iter().enumerate().map(|(index, item)| {
                    item.render(self, settings, index, GENERAL_ITEMS.len(), cx)
                }),
            )
            .into_any_element()
    }
}
