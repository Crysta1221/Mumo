use anyhow::Context as _;
use gpui_kit::{AnyWindowHandle, App, Entity, Global, QuitMode};
use mumo_ui::Workspace;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};

use super::hwnd_bridge::{hwnd, show_and_focus};

struct SystemTray {
    _icon: TrayIcon,
}

impl Global for SystemTray {}

enum TrayAction {
    Show,
    Quit,
}

pub(crate) fn install(
    handle: AnyWindowHandle,
    view: Entity<Workspace>,
    cx: &mut App,
) -> anyhow::Result<()> {
    let open = MenuItem::with_id("show", mumo_ui::ui_text!("shell.install.mumo"), true, None);
    let quit = MenuItem::with_id("quit", mumo_ui::ui_text!("shell.install.quit"), true, None);
    let menu = Menu::with_items(&[&open, &quit])?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(mumo_ui::ui_text!("shell.install.tooltip"))
        .with_menu_on_left_click(false)
        .with_icon(Icon::from_resource(1, Some((16, 16)))?)
        .build()?;
    handle.update(cx, |_, window, cx| {
        hwnd(window).context("the Mumo window has no HWND")?;
        window.on_window_should_close(cx, move |window, cx| {
            if view.read(cx).minimize_to_tray() {
                if let Some(native) = hwnd(window) {
                    unsafe {
                        let _ = ShowWindow(native, SW_HIDE);
                    }
                }
            } else {
                cx.quit();
            }
            false
        });
        Ok::<_, anyhow::Error>(())
    })??;

    cx.set_quit_mode(QuitMode::Explicit);
    cx.set_global(SystemTray { _icon: tray });
    let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
    let menu_send = send.clone();
    let quit_id = quit.id().clone();
    let open_id = open.id().clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        let action = if event.id == quit_id {
            TrayAction::Quit
        } else if event.id == open_id {
            TrayAction::Show
        } else {
            return;
        };
        let _ = menu_send.send(action);
    })));
    TrayIconEvent::set_event_handler(Some(move |event| {
        if matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            let _ = send.send(TrayAction::Show);
        }
    }));
    cx.spawn(async move |cx| {
        while let Some(action) = receive.recv().await {
            match action {
                TrayAction::Show => {
                    let _ = handle.update(cx, |_, window, _| {
                        if let Some(native) = hwnd(window) {
                            show_and_focus(native);
                        }
                    });
                }
                TrayAction::Quit => {
                    cx.update(|cx| cx.quit());
                    break;
                }
            }
        }
    })
    .detach();
    Ok(())
}
