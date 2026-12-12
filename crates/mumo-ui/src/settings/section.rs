use crate::assets::PhosphorIcon as I;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Snapshot,
    Speech,
    Appearance,
    Providers,
    Models,
    Styles,
    Glossary,
    Shortcuts,
    About,
}

impl SettingsSection {
    pub(super) const ALL: [Self; 10] = [
        Self::General,
        Self::Snapshot,
        Self::Speech,
        Self::Appearance,
        Self::Providers,
        Self::Models,
        Self::Styles,
        Self::Glossary,
        Self::Shortcuts,
        Self::About,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::General => ui_text!("settings.navigation.general"),
            Self::Snapshot => ui_text!("common.snapshot"),
            Self::Speech => ui_text!("common.read_aloud"),
            Self::Appearance => ui_text!("settings.navigation.appearance"),
            Self::Providers => ui_text!("common.providers"),
            Self::Models => ui_text!("settings.navigation.model_assignment"),
            Self::Styles => ui_text!("common.writing_style"),
            Self::Glossary => ui_text!("common.glossary"),
            Self::Shortcuts => ui_text!("settings.navigation.shortcuts"),
            Self::About => ui_text!("settings.navigation.about"),
        }
    }

    pub(super) fn subtitle(self) -> &'static str {
        match self {
            Self::General => ui_text!("settings.navigation.general_summary"),
            Self::Snapshot => ui_text!("settings.navigation.snapshot_summary"),
            Self::Speech => ui_text!("settings.navigation.speech_summary"),
            Self::Appearance => ui_text!("settings.navigation.appearance_summary"),
            Self::Providers => ui_text!("settings.navigation.providers_summary"),
            Self::Models => ui_text!("settings.navigation.models_summary"),
            Self::Styles => ui_text!("settings.navigation.writing_style_summary"),
            Self::Glossary => ui_text!("settings.navigation.glossary_summary"),
            Self::Shortcuts => ui_text!("settings.navigation.shortcuts_summary"),
            Self::About => ui_text!("settings.navigation.about_summary"),
        }
    }

    pub(super) fn icon(self) -> I {
        match self {
            Self::General => I::Sliders,
            Self::Snapshot => I::Crop,
            Self::Speech => I::SpeakerHigh,
            Self::Appearance => I::Palette,
            Self::Providers => I::Plug,
            Self::Models => I::Sparkle,
            Self::Styles => I::TextAa,
            Self::Glossary => I::BookBookmark,
            Self::Shortcuts => I::Keyboard,
            Self::About => I::Info,
        }
    }
}
