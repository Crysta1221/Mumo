//! Single-instance guard backed by a named Windows mutex.

#[cfg(windows)]
mod imp {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::{Path, PathBuf};

    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WPARAM,
    };
    use windows::Win32::System::Threading::{
        CreateMutexW, GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, EnumWindows, GetWindowTextW, GetWindowThreadProcessId,
        IsIconic, PostMessageW, RegisterWindowMessageW, SW_RESTORE, SW_SHOW, SetForegroundWindow,
        ShowWindow,
    };
    use windows::core::{BOOL, PCWSTR, PWSTR, w};

    const MUTEX_NAME: PCWSTR = w!("Local\\dev.crystaworld.mumo.single-instance");
    const WAKE_MESSAGE_NAME: PCWSTR = w!("MumoSingleInstanceWake");
    const MAIN_TITLE: &str = "Mumo";

    pub(crate) fn wake_message() -> u32 {
        unsafe { RegisterWindowMessageW(WAKE_MESSAGE_NAME) }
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
            let _ = EnumWindows(Some(find_main_window), LPARAM(&mut state as *mut _ as isize));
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
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                } else {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                }
                let _ = SetForegroundWindow(hwnd);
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
        let process =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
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

#[cfg(windows)]
pub(crate) use imp::wake_message;
pub(crate) use imp::acquire;
#[cfg(not(windows))]
#[allow(unused_imports)]
pub(crate) use imp::SingleInstanceGuard;
