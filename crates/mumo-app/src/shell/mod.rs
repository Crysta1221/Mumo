pub(crate) mod single_instance;

#[cfg(windows)]
pub(crate) mod capture_hud_window;
#[cfg(windows)]
pub(crate) mod hwnd_bridge;
#[cfg(windows)]
pub(crate) mod tray;
