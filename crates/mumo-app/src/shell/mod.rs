#[cfg(not(windows))]
pub(crate) mod single_instance;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{capture_hud_window, single_instance, tray};
