#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod shell;

use anyhow::Context as _;
#[cfg(windows)]
use gpui_kit::{App, Entity, Window};
use gpui_kit::{AppContext, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use mumo_core::paths::{APP_IDENTIFIER, AppPaths};
#[cfg(windows)]
use mumo_core::theme::ColorScheme;
use mumo_ui::{Workspace, WorkspaceServices};
#[cfg(windows)]
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

fn main() -> anyhow::Result<()> {
    let Some(_instance) = shell::single_instance::acquire() else {
        return Ok(());
    };
    let paths = AppPaths::discover_for_startup();
    #[cfg(windows)]
    let paths = paths.inspect_err(show_data_directory_error);
    let paths = paths?;
    let worker_threads = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 4));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(worker_threads)
        .max_blocking_threads(16)
        .thread_keep_alive(std::time::Duration::from_secs(10))
        .enable_all()
        .build()
        .context("start the background runtime")?;
    let runtime_handle = runtime.handle().clone();
    // Kick off settings, model catalog, and history index disk I/O before GPUI/font initialization.
    let mut services = WorkspaceServices::new(paths.clone(), runtime_handle.clone());

    gpui_kit::application()
        .with_assets(mumo_ui::MumoAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            mumo_ui::init(cx);
            let snapshot = match mumo_core::snapshot::init(paths, runtime_handle.clone()) {
                Ok((snapshot, events)) => Some((snapshot, events)),
                Err(error) => {
                    eprintln!("Could not start the snapshot controller: {error}");
                    None
                }
            };
            if let Some((snapshot, _)) = &snapshot {
                services = services.with_snapshot(snapshot.clone());
            }
            #[cfg(windows)]
            let revealed = Rc::new(Cell::new(false));
            #[cfg(windows)]
            let view_slot: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::new(RefCell::new(None));
            #[cfg(windows)]
            {
                let revealed_ready = revealed.clone();
                let view_ready = view_slot.clone();
                services = services.with_on_ready(move |window, cx| {
                    reveal_main_window(&revealed_ready, &view_ready, window, cx);
                });
            }
            let options = WindowOptions {
                app_id: Some(APP_IDENTIFIER.into()),
                window_bounds: Some(WindowBounds::centered(None, size(px(960.), px(640.)), cx)),
                window_min_size: Some(size(px(420.), px(520.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Mumo".into()),
                    appears_transparent: cfg!(windows),
                    traffic_light_position: None,
                }),
                show: !cfg!(windows),
                ..Default::default()
            };

            let opening = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| Workspace::new(services, window, cx))
            });
            cx.spawn(async move |cx| {
                let opened = opening.await;
                cx.update(move |cx| match opened {
                    Ok((handle, view)) => {
                        #[cfg(windows)]
                        {
                            *view_slot.borrow_mut() = Some(view.clone());
                            // Readiness can precede completion of open_window.
                            if revealed.get() {
                                let _ = handle.update(cx, |_, window, cx| {
                                    view.update(cx, |workspace, cx| {
                                        workspace.focus_composer(window, cx)
                                    });
                                });
                            }
                            let revealed_watchdog = revealed.clone();
                            let view_watchdog = view_slot.clone();
                            cx.spawn(async move |cx| {
                                cx.background_executor()
                                    .timer(Duration::from_millis(1200))
                                    .await;
                                let _ = handle.update(cx, |_, window, cx| {
                                    reveal_main_window(
                                        &revealed_watchdog,
                                        &view_watchdog,
                                        window,
                                        cx,
                                    );
                                });
                            })
                            .detach();
                        }
                        #[cfg(windows)]
                        if let Err(error) = shell::single_instance::install_wake(handle, cx) {
                            eprintln!("Could not receive single-instance wake messages: {error:#}");
                        }
                        #[cfg(windows)]
                        if let Err(error) = shell::tray::install(handle, view.clone(), cx) {
                            eprintln!("Could not create the system tray icon: {error:#}");
                        }
                        #[cfg(windows)]
                        if let Some((snapshot, events)) = snapshot {
                            install_capture_hud(snapshot, events, view, runtime_handle, cx);
                        }
                        #[cfg(not(windows))]
                        {
                            let _ = (handle, view, snapshot);
                        }
                        cx.on_app_quit(|_| {
                            mumo_core::byok::managed_local::shutdown();
                            mumo_core::snapshot::shutdown();
                            async {}
                        })
                        .detach();
                        #[cfg(not(windows))]
                        cx.activate(true);
                    }
                    Err(error) => {
                        eprintln!("Could not open Mumo: {error:#}");
                        cx.quit();
                    }
                });
            })
            .detach();
        });
    Ok(())
}

#[cfg(windows)]
fn show_data_directory_error(error: &anyhow::Error) {
    use windows::{
        Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
        core::{PCWSTR, w},
    };

    mumo_ui::i18n::apply_settings(&mumo_core::storage::SettingsFile::default());
    let label = mumo_ui::ui_text!("shell.startup.data_directory_error");
    let message: Vec<u16> = format!("{label}\r\n\r\n{error:#}")
        .encode_utf16()
        .chain([0])
        .collect();
    // The message and title are terminated and live for the duration of this call.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(message.as_ptr()),
            w!("Mumo"),
            MB_OK | MB_ICONERROR,
        )
    };
}

#[cfg(windows)]
fn reveal_main_window(
    revealed: &Cell<bool>,
    view_slot: &RefCell<Option<Entity<Workspace>>>,
    window: &mut Window,
    cx: &mut App,
) {
    if revealed.replace(true) {
        return;
    }
    window.activate_window();
    cx.activate(true);
    if let Some(view) = view_slot.borrow().as_ref() {
        view.update(cx, |workspace, cx| workspace.focus_composer(window, cx));
    }
}

#[cfg(windows)]
fn install_capture_hud(
    snapshot: mumo_core::snapshot::Snapshot,
    events: tokio::sync::mpsc::UnboundedReceiver<mumo_core::snapshot::UiEvent>,
    workspace: gpui_kit::Entity<Workspace>,
    runtime: tokio::runtime::Handle,
    cx: &mut App,
) {
    let weak = workspace.downgrade();
    use shell::capture_hud_window::Selection;

    let selected = move |selection, cx: &mut App| {
        let _ = weak.update(cx, |workspace, cx| match selection {
            Selection::Model(reference) => workspace.set_snapshot_model(&reference, cx),
            Selection::ShortcutUnavailable(keys) => workspace.snapshot_shortcut_error(keys, cx),
            Selection::Languages { source, target } => {
                workspace.set_snapshot_languages(&source, &target, cx)
            }
        });
    };
    let colors = |cx: &App| {
        mumo_ui::theme(cx).unwrap_or_else(|| mumo_core::theme::space_palette(ColorScheme::Light))
    };
    if let Err(error) =
        shell::capture_hud_window::install(snapshot, events, runtime, selected, colors, cx)
    {
        eprintln!("Could not create the capture toolbar: {error:#}");
    }
}
