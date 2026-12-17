#[macro_use]
pub mod i18n;

pub mod assets;
pub mod components;
mod composer;
pub mod document;
mod message;
pub mod motion;
mod onboarding;
mod preferences;
mod providers;
mod settings;
mod snapshot_download;
pub mod speech_controller;
mod turn_config;
pub mod typography;
mod window;
mod workspace;

pub use assets::MumoAssets;
pub use message::correction::diff;
pub use window::{background_layer, theme_sync};
pub use workspace::{Workspace, WorkspaceServices};

/// The palette the workspace currently draws with, so auxiliary windows (the capture HUD)
/// follow the main window's theme without holding a reference to the workspace entity.
#[derive(Clone, Copy)]
pub struct MumoTheme(pub mumo_core::theme::ThemePalette);

impl gpui_kit::Global for MumoTheme {}

pub fn theme(cx: &gpui_kit::App) -> Option<mumo_core::theme::ThemePalette> {
    cx.try_global::<MumoTheme>().map(|theme| theme.0)
}

pub fn init(cx: &mut gpui_kit::App) {
    theme_sync::init_text_selection(cx);
    settings::register_settings_bindings(cx);
    components::tooltip::init(cx);
    gpui_kit::base::TooltipDefaults::new()
        .with_show_delay(std::time::Duration::ZERO)
        .install(cx);
    if let Err(error) = assets::add_fonts(cx) {
        eprintln!("Could not load the Mumo fonts: {error:#}");
    }
}
