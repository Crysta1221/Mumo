mod cards;
mod colors;
mod editor;
mod marketplace;
mod page;
mod preview;
mod refresh;

use colors::ThemeColorInputs;
pub(crate) use preview::mode_preview;
use refresh::{ThemePreview, ThemeRefresh};

use std::{fs, path::PathBuf, time::Duration};

use gpui_kit::{
    Anchor, AnyElement, AppContext as _, Context, Entity, Focusable as _, FontWeight,
    InteractiveElement, IntoElement, ParentElement, ScrollHandle, SharedString, Styled, Window,
    base::input::{Input, InputEvent, InputState},
    div, linear_color_stop, linear_gradient,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    storage::SettingsFile,
    theme::{
        Color, ColorScheme, DEFAULT_THEME_ID, PRESETS, Theme, ThemePalette, ThemeSource,
        ThemeToken, background_image, parse_theme, preset,
    },
};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon, icon_weighted},
    components::{
        ButtonSize, ButtonVariant, SelectOption, SelectSize, mumo_button, mumo_select, mumo_switch,
        reveal, with_tooltip,
    },
    motion::{mix_color_oklch, rgba_alpha},
};

use crate::settings::{
    SettingsChange, SettingsView,
    parts::{
        back_button, field_label, group_row, group_surface, input_shell, row_copy, section_heading,
        settings_group, settings_subpage, surface_border,
    },
};

#[derive(Clone, Copy)]
pub(crate) struct Swatch {
    pub(crate) bg: Color,
    pub(crate) surface: Color,
    pub(crate) accent: Color,
}

impl Swatch {
    pub(crate) fn from_palette(p: &ThemePalette) -> Self {
        Self {
            bg: p.background,
            surface: p.card,
            accent: p.primary,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ThemeSwatches {
    pub(crate) light: Swatch,
    pub(crate) dark: Swatch,
}

pub(crate) fn theme_to_app_theme(preset: &mumo_core::theme::ThemePreset) -> Theme {
    preset.to_theme()
}

pub fn custom_themes(settings: &SettingsFile) -> Vec<Theme> {
    settings
        .extra
        .get("customThemes")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

pub fn all_themes(settings: &SettingsFile) -> Vec<Theme> {
    let mut list: Vec<Theme> = PRESETS.iter().map(theme_to_app_theme).collect();
    list.extend(custom_themes(settings));
    list
}

fn active_theme_id(settings: &SettingsFile) -> &str {
    settings
        .extra
        .get("themeId")
        .and_then(Value::as_str)
        .unwrap_or(DEFAULT_THEME_ID)
}

const MARKETPLACE_OPTIONS: &str = "marketplaceThemeOptions";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ThemeCategory {
    Presets,
    Marketplace,
    Imported,
}

impl ThemeCategory {
    const ALL: [Self; 3] = [Self::Presets, Self::Marketplace, Self::Imported];

    fn for_id(id: &str) -> Self {
        if preset(id).is_some() {
            Self::Presets
        } else if marketplace_pack_id(id).is_some() {
            Self::Marketplace
        } else {
            Self::Imported
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Presets => ui_text!("settings.appearance.category.presets"),
            Self::Marketplace => ui_text!("settings.appearance.category.marketplace"),
            Self::Imported => ui_text!("settings.appearance.category.imported"),
        }
    }
}

fn choose_theme(settings: &mut SettingsFile, id: &str, side: ColorScheme, current: ColorScheme) {
    if let Some(pack) = marketplace_pack_id(id) {
        set_marketplace_option(settings, pack, scheme_key(side), id.to_owned());
    }
    if side != current {
        settings.theme = scheme_key(side).to_owned();
    }
    settings.extra.insert("themeId".into(), json!(id));
}

fn marketplace_pack_id(id: &str) -> Option<&str> {
    let mut parts = id.splitn(3, '/');
    let publisher = parts.next()?;
    let package = parts.next()?;
    parts.next().filter(|path| !path.is_empty())?;
    (publisher.starts_with("open-vsx:") && !package.is_empty())
        .then(|| &id[..publisher.len() + 1 + package.len()])
}

fn scheme_key(scheme: ColorScheme) -> &'static str {
    match scheme {
        ColorScheme::Light => "light",
        ColorScheme::Dark => "dark",
    }
}

fn set_marketplace_option(settings: &mut SettingsFile, pack: &str, key: &str, value: String) {
    let options = settings
        .extra
        .entry(MARKETPLACE_OPTIONS.into())
        .or_default();
    if !options.is_object() {
        *options = json!({});
    }
    let option = &mut options[pack];
    if !option.is_object() {
        *option = json!({});
    }
    option[key] = Value::String(value);
}

fn has_palette(theme: &Theme, scheme: ColorScheme) -> bool {
    match scheme {
        ColorScheme::Light => !theme.light.is_empty(),
        ColorScheme::Dark => !theme.dark.is_empty(),
    }
}

fn preferred_variant<'a>(
    settings: &SettingsFile,
    pack: &str,
    scheme: ColorScheme,
    variants: &[&'a Theme],
    active_id: &str,
) -> &'a Theme {
    let saved = settings
        .extra
        .get(MARKETPLACE_OPTIONS)
        .and_then(|options| options[pack][scheme_key(scheme)].as_str());
    variants
        .iter()
        .copied()
        .find(|theme| Some(theme.id.as_str()) == saved && has_palette(theme, scheme))
        .or_else(|| {
            variants
                .iter()
                .copied()
                .find(|theme| theme.id == active_id && has_palette(theme, scheme))
        })
        .or_else(|| {
            variants
                .iter()
                .copied()
                .find(|theme| has_palette(theme, scheme))
        })
        .or_else(|| variants.iter().copied().find(|theme| theme.id == active_id))
        .unwrap_or(variants[0])
}

fn active_theme(settings: &SettingsFile, scheme: ColorScheme) -> Theme {
    let id = active_theme_id(settings);
    if let Some(preset) = preset(id) {
        return preset.to_theme();
    }
    let themes = custom_themes(settings);
    let Some(active) = themes.iter().find(|theme| theme.id == id) else {
        return PRESETS[0].to_theme();
    };
    if let Some(pack) = marketplace_pack_id(id) {
        let variants: Vec<_> = themes
            .iter()
            .filter(|theme| marketplace_pack_id(&theme.id) == Some(pack))
            .collect();
        preferred_variant(settings, pack, scheme, &variants, id).clone()
    } else {
        active.clone()
    }
}

pub(crate) fn theme_palette(settings: &SettingsFile, scheme: ColorScheme) -> ThemePalette {
    active_theme(settings, scheme).palette(scheme)
}

pub fn export_theme_json(theme: &Theme) -> String {
    let light = theme.palette(ColorScheme::Light);
    let dark = theme.palette(ColorScheme::Dark);
    let side_map = |palette: &ThemePalette| -> Map<String, Value> {
        let mut map = Map::new();
        for token in ThemeToken::ALL {
            let mut key = format!("{token:?}");
            if let Some(first) = key.get_mut(..1) {
                first.make_ascii_lowercase();
            }
            map.insert(key, Value::String(palette.get(*token).to_string()));
        }
        map
    };
    let doc = json!({
        "name": theme.name,
        "colors": {
            "light": Value::Object(side_map(&light)),
            "dark": Value::Object(side_map(&dark)),
        }
    });
    serde_json::to_string_pretty(&doc).unwrap_or_default()
}

pub(in crate::settings) struct AppearanceState {
    pub(in crate::settings) copied_theme_id: Option<String>,
    pub(in crate::settings) deleting_theme: Option<(String, String)>,
    pub(in crate::settings) opacity_input: Entity<InputState>,
    pub(in crate::settings) editor: Option<ThemeEditorDraft>,
    pub(in crate::settings) theme_page_open: bool,
    pub(in crate::settings) theme_filter: Entity<InputState>,
    theme_scroll: ScrollHandle,
    refresh: Option<ThemeRefresh>,
    preview: Option<ThemePreview>,
    import_dialog: Option<marketplace::ImportDialog>,
}

pub(in crate::settings) struct ThemeEditorDraft {
    pub(in crate::settings) editing_id: Option<String>,
    pub(in crate::settings) title: String,
    pub(in crate::settings) save_label: &'static str,
    pub(in crate::settings) theme: Theme,
    pub(in crate::settings) name_input: Entity<InputState>,
    color_side: ColorScheme,
    colors: ThemeColorInputs,
    pub(in crate::settings) scroll: ScrollHandle,
}

impl AppearanceState {
    pub(in crate::settings) fn new(
        settings: &SettingsFile,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Self {
        let theme_filter = cx.new(|cx| {
            let label = ui_text!("settings.appearance.category.search");
            let mut input = InputState::new(window, cx).placeholder(label);
            input.set_accessibility(
                gpui_kit::base::input::InputAccessibility::new(None).with_label(Some(label.into())),
            );
            input
        });
        cx.subscribe_in(
            &theme_filter,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(appearance) = &this.appearance
                {
                    appearance
                        .theme_scroll
                        .set_offset(gpui_kit::point(px(0.), px(0.)));
                    cx.notify();
                }
            },
        )
        .detach();
        let initial_opacity = background_opacity(settings);
        let opacity_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("0.15")
                .default_value(format!("{initial_opacity}"))
        });
        cx.subscribe_in(
            &opacity_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    return;
                }
                let raw = state.read(cx).value();
                let trimmed = raw.trim();
                if let Ok(parsed) = trimmed.parse::<f64>()
                    && parsed.is_finite()
                {
                    let sanitized = background_image::sanitize_opacity(parsed);
                    state.update(cx, |input, cx| {
                        input.set_value(format!("{sanitized}"), window, cx);
                    });
                    this.set_extra(
                        SettingsChange::Theme,
                        "backgroundImageOpacity",
                        sanitized,
                        cx,
                    );
                } else {
                    let current = background_opacity(&this.store.snapshot());
                    state.update(cx, |input, cx| {
                        input.set_value(format!("{current}"), window, cx);
                    });
                }
            },
        )
        .detach();

        Self {
            copied_theme_id: None,
            deleting_theme: None,
            opacity_input,
            editor: None,
            theme_page_open: false,
            theme_filter,
            theme_scroll: ScrollHandle::new(),
            refresh: None,
            preview: None,
            import_dialog: None,
        }
    }

    pub(in crate::settings) fn clear_import(&mut self) {
        self.import_dialog = None;
    }
}

pub fn background_enabled(settings: &SettingsFile) -> bool {
    settings
        .extra
        .get("backgroundImageEnabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

pub fn background_path(settings: &SettingsFile) -> String {
    settings
        .extra
        .get("backgroundImage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

pub fn background_opacity(settings: &SettingsFile) -> f64 {
    settings
        .extra
        .get("backgroundImageOpacity")
        .and_then(Value::as_f64)
        .map_or(
            background_image::DEFAULT_BACKGROUND_OPACITY,
            background_image::sanitize_opacity,
        )
}

pub fn background_mode(settings: &SettingsFile) -> background_image::BackgroundImageMode {
    settings
        .extra
        .get("backgroundImageMode")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

fn appearance_setting(settings: &SettingsFile) -> &str {
    settings.theme.as_str()
}

impl SettingsView {
    pub(in crate::settings) fn pick_background_image(&mut self, cx: &mut Context<Self>) {
        let task = self.runtime.spawn_blocking(|| {
            rfd::FileDialog::new()
                .add_filter(
                    ui_text!("settings.appearance.pick_background_image.image_file"),
                    background_image::IMAGE_EXTENSIONS,
                )
                .pick_file()
        });
        cx.spawn(async move |weak, cx| {
            let Some(path): Option<PathBuf> = task.await.ok().flatten() else {
                return;
            };
            let path_str = path.to_string_lossy().into_owned();
            let _ = weak.update(cx, |this, cx| {
                this.set_extra(SettingsChange::Theme, "backgroundImage", path_str, cx);
            });
        })
        .detach();
    }

    pub(in crate::settings) fn copy_theme_json(&mut self, theme: &Theme, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(export_theme_json(
            theme,
        )));
        let copied_id = theme.id.clone();
        if let Some(st) = &mut self.appearance {
            st.copied_theme_id = Some(copied_id.clone());
        }
        cx.notify();
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(st) = &mut this.appearance
                    && st.copied_theme_id.as_deref() == Some(copied_id.as_str())
                {
                    st.copied_theme_id = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marketplace_variants_follow_the_saved_side_and_legacy_selection() {
        let pack = "open-vsx:test/color-pack";
        let light_id = format!("{pack}/light.json");
        let dark_id = format!("{pack}/dark.json");
        let alternate_id = format!("{pack}/alternate.json");
        let variant = |id: String, side: &str, background: &str| {
            let json = json!({
                "name": &id,
                "type": side,
                "colors": { "editor.background": background, "editor.foreground": "#aabbcc" }
            });
            let mut theme = parse_theme(&json.to_string(), None).unwrap().theme;
            theme.id = id;
            theme
        };
        let light = variant(light_id, "light", "#eeeeee");
        let dark = variant(dark_id, "dark", "#101010");
        let alternate = variant(alternate_id.clone(), "dark", "#303035");
        let mut settings = SettingsFile::default();
        settings.extra.insert("themeId".into(), json!(dark.id));
        settings
            .extra
            .insert("customThemes".into(), json!([light, dark, alternate]));

        assert_eq!(
            theme_palette(&settings, ColorScheme::Light).content,
            Color::new(0xeeeeee)
        );
        assert_eq!(
            theme_palette(&settings, ColorScheme::Dark).content,
            Color::new(0x101010)
        );

        set_marketplace_option(&mut settings, pack, "dark", alternate_id);
        assert_eq!(
            theme_palette(&settings, ColorScheme::Dark).content,
            Color::new(0x303035)
        );
        assert_eq!(
            theme_palette(&settings, ColorScheme::Light).content,
            Color::new(0xeeeeee)
        );
    }
}
