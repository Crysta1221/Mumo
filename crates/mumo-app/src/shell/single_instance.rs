//! Single-instance guard backed by a named Windows mutex.

#[cfg(windows)]
pub(crate) fn install_wake(
    handle: gpui_kit::AnyWindowHandle,
    cx: &mut gpui_kit::App,
) -> anyhow::Result<()> {
    use anyhow::Context as _;

    handle.update(cx, |_, window, _| {
        let hwnd = super::hwnd_bridge::hwnd(window).context("the Mumo window has no HWND")?;
        imp::attach_wake_handler(hwnd, imp::wake_message())
    })?
}

#[cfg(windows)]
mod imp {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::{Path, PathBuf};

    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
    };
    use windows::Win32::System::Threading::{
        CreateMutexW, GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, EnumWindows, GetWindowTextW, GetWindowThreadProcessId,
        PostMessageW, RegisterWindowMessageW, WM_NCDESTROY,
    };
    use windows::core::{BOOL, PCWSTR, PWSTR, w};

    use crate::shell::hwnd_bridge::show_and_focus;

    const MUTEX_NAME: PCWSTR = w!("Local\\dev.crystaworld.mumo.single-instance");
    const WAKE_MESSAGE_NAME: PCWSTR = w!("MumoSingleInstanceWake");
    const MAIN_TITLE: &str = "Mumo";

    const WAKE_SUBCLASS_ID: usize = 1;

    pub(super) fn wake_message() -> u32 {
        unsafe { RegisterWindowMessageW(WAKE_MESSAGE_NAME) }
    }

    pub(super) fn attach_wake_handler(hwnd: HWND, message: u32) -> anyhow::Result<()> {
        if message != 0 {
            let installed = unsafe {
                SetWindowSubclass(
                    hwnd,
                    Some(wake_subclass),
                    WAKE_SUBCLASS_ID,
                    message as usize,
                )
            };
            anyhow::ensure!(
                installed.as_bool(),
                "could not install the single-instance wake handler"
            );
        }
        Ok(())
    }

    unsafe extern "system" fn wake_subclass(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        id: usize,
        wake_message: usize,
    ) -> LRESULT {
        // A wake can arrive while GPUI is inside another update; only touch the HWND.
        if message as usize == wake_message {
            show_and_focus(hwnd);
            return LRESULT(0);
        }
        if message == WM_NCDESTROY {
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(wake_subclass), id);
            }
        }
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    /// Keeps the single-instance mutex handle alive until the process exits.
    pub(crate) struct SingleInstanceGuard {
        handle: HANDLE,
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if !self.handle.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }

    /// Acquires the single-instance lock, or focuses the running instance and returns `None`.
    pub(crate) fn acquire() -> Option<SingleInstanceGuard> {
        let handle = unsafe { CreateMutexW(None, false, MUTEX_NAME) }.ok()?;
        let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already_exists {
            unsafe {
                let _ = CloseHandle(handle);
            }
            focus_existing_window();
            return None;
        }
        Some(SingleInstanceGuard { handle })
    }

    struct SearchState {
        current_pid: u32,
        current_exe: Option<PathBuf>,
        found: Option<(HWND, u32)>,
    }

    fn focus_existing_window() {
        let mut state = SearchState {
            current_pid: unsafe { GetCurrentProcessId() },
            current_exe: std::env::current_exe().ok(),
            found: None,
        };
        unsafe {
            let _ = EnumWindows(
                Some(find_main_window),
                LPARAM(&mut state as *mut _ as isize),
            );
        }
        let Some((hwnd, pid)) = state.found else {
            return;
        };
        unsafe {
            let _ = AllowSetForegroundWindow(pid);
            let msg = wake_message();
            if msg != 0 {
                let _ = PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(0));
            } else {
                show_and_focus(hwnd);
            }
        }
    }

    unsafe extern "system" fn find_main_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = unsafe { &mut *(lparam.0 as *mut SearchState) };
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid == 0 || pid == state.current_pid {
            return true.into();
        }

        let mut title_buf = [0u16; 128];
        let len = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
        if len <= 0 {
            return true.into();
        }
        if String::from_utf16_lossy(&title_buf[..len as usize]) != MAIN_TITLE {
            return true.into();
        }

        if let Some(current_exe) = &state.current_exe
            && let Some(window_exe) = process_image(pid)
            && !paths_match(current_exe, &window_exe)
        {
            return true.into();
        }

        state.found = Some((hwnd, pid));
        false.into()
    }

    fn process_image(pid: u32) -> Option<PathBuf> {
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        let ok = unsafe {
            QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut len,
            )
        };
        unsafe {
            let _ = CloseHandle(process);
        }
        ok.ok()?;
        Some(PathBuf::from(OsString::from_wide(&buffer[..len as usize])))
    }

    fn paths_match(a: &Path, b: &Path) -> bool {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::Win32::UI::{
            Shell::GetWindowSubclass,
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
            },
        };

        struct MessageWindow(HWND);

        impl Drop for MessageWindow {
            fn drop(&mut self) {
                let _ = unsafe { DestroyWindow(self.0) };
            }
        }

        #[test]
        fn wake_handler_registers_without_a_tray_icon() {
            // A message-only test window is never shown and does not become active.
            let window = MessageWindow(unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    w!(""),
                    WINDOW_STYLE::default(),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    None,
                    None,
                )
                .expect("create a message-only test window")
            });
            let message = WM_APP + 1;
            attach_wake_handler(window.0, message).unwrap();
            let mut installed_message = 0;
            let registered = unsafe {
                GetWindowSubclass(
                    window.0,
                    Some(wake_subclass),
                    WAKE_SUBCLASS_ID,
                    Some(&mut installed_message),
                )
            };
            assert!(registered.as_bool());
            assert_eq!(installed_message, message as usize);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    /// No-op single-instance guard on non-Windows targets.
    pub(crate) struct SingleInstanceGuard;

    /// Always succeeds on non-Windows targets.
    pub(crate) fn acquire() -> Option<SingleInstanceGuard> {
        Some(SingleInstanceGuard)
    }
}

#[cfg(not(windows))]
#[allow(unused_imports)]
pub(crate) use imp::SingleInstanceGuard;
pub(crate) use imp::acquire;
