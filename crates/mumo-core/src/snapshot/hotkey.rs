//! Dedicated Win32 hidden message window thread for global Snapshot hotkeys and display-change cleanup.

/// Parsed modifier flags (`MOD_*`) and virtual-key code (`VK_*`) for `RegisterHotKey`.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HotkeySpec {
    pub mods: u32,
    pub vk: u32,
}

#[cfg(any(windows, test))]
const MOD_ALT_BIT: u32 = 0x0001;
#[cfg(any(windows, test))]
const MOD_CONTROL_BIT: u32 = 0x0002;
#[cfg(any(windows, test))]
const MOD_SHIFT_BIT: u32 = 0x0004;
#[cfg(any(windows, test))]
const MOD_WIN_BIT: u32 = 0x0008;

/// Parses a shortcut string such as `"Ctrl+Alt+T"` or `"Ctrl+Alt+Space"` into Win32 modifiers
/// and virtual-key code.
#[cfg(any(windows, test))]
pub(crate) fn parse_hotkey(spec: &str) -> Option<HotkeySpec> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut mods = 0u32;
    let mut key_token: Option<&str> = None;

    for raw in trimmed.split('+') {
        let token = raw.trim();
        if token.is_empty() {
            return None;
        }
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL_BIT,
            "alt" | "option" => mods |= MOD_ALT_BIT,
            "shift" => mods |= MOD_SHIFT_BIT,
            "win" | "super" | "meta" | "cmd" => mods |= MOD_WIN_BIT,
            _ => {
                if key_token.is_some() {
                    return None;
                }
                key_token = Some(token);
            }
        }
    }

    let vk = parse_vk(key_token?)?;
    Some(HotkeySpec { mods, vk })
}

#[cfg(any(windows, test))]
fn parse_vk(token: &str) -> Option<u32> {
    let lower = token.to_ascii_lowercase();
    if lower.len() == 1 {
        let ch = lower.as_bytes()[0];
        return match ch {
            b'a'..=b'z' => Some((ch - b'a' + b'A') as u32),
            b'0'..=b'9' => Some(ch as u32),
            b',' => Some(0xBC),  // VK_OEM_COMMA
            b'.' => Some(0xBE),  // VK_OEM_PERIOD
            b'-' => Some(0xBD),  // VK_OEM_MINUS
            b'=' => Some(0xBB),  // VK_OEM_PLUS
            b'/' => Some(0xBF),  // VK_OEM_2
            b';' => Some(0xBA),  // VK_OEM_1
            b'[' => Some(0xDB),  // VK_OEM_4
            b']' => Some(0xDD),  // VK_OEM_6
            b'\\' => Some(0xDC), // VK_OEM_5
            b'`' => Some(0xC0),  // VK_OEM_3
            b'\'' => Some(0xDE), // VK_OEM_7
            _ => None,
        };
    }

    if let Some(rest) = lower.strip_prefix('f')
        && let Ok(num) = rest.parse::<u32>()
        && (1..=24).contains(&num)
    {
        return Some(0x70 + num - 1);
    }

    match lower.as_str() {
        "space" => Some(0x20),
        "enter" | "return" => Some(0x0D),
        "tab" => Some(0x09),
        "esc" | "escape" => Some(0x1B),
        "backspace" => Some(0x08),
        "delete" | "del" => Some(0x2E),
        "insert" | "ins" => Some(0x2D),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "pageup" | "pgup" => Some(0x21),
        "pagedown" | "pgdn" => Some(0x22),
        "up" | "arrowup" => Some(0x26),
        "down" | "arrowdown" => Some(0x28),
        "left" | "arrowleft" => Some(0x25),
        "right" | "arrowright" => Some(0x27),
        "comma" => Some(0xBC),
        "period" => Some(0xBE),
        "plus" => Some(0xBB),
        "minus" => Some(0xBD),
        _ => None,
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::{Mutex, mpsc};
    use std::thread::JoinHandle;

    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG,
        PostMessageW, PostQuitMessage, RegisterClassExW, TranslateMessage, WM_APP, WM_DESTROY,
        WM_DISPLAYCHANGE, WM_HOTKEY, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_OVERLAPPED,
    };
    use windows::core::{PCWSTR, w};

    use super::parse_hotkey;

    const CLASS_NAME: PCWSTR = w!("MumoSnapshotHotkey");
    const HK_CAPTURE: i32 = 1;
    const HK_PEEK: i32 = 2;
    const HK_ESC: i32 = 3;

    const WM_APP_SYNC: u32 = WM_APP + 1;
    const WM_APP_ESC: u32 = WM_APP + 2;
    const WM_APP_QUIT: u32 = WM_APP + 3;

    #[derive(Default, Clone)]
    struct DesiredState {
        enabled: bool,
        capture: String,
        peek: String,
        esc_active: bool,
    }

    struct HotkeyThread {
        hwnd: isize,
        join: Option<JoinHandle<()>>,
    }

    static DESIRED: Mutex<DesiredState> = Mutex::new(DesiredState {
        enabled: false,
        capture: String::new(),
        peek: String::new(),
        esc_active: false,
    });
    static THREAD: Mutex<Option<HotkeyThread>> = Mutex::new(None);
    static HOTKEY_HWND: AtomicIsize = AtomicIsize::new(0);

    pub(crate) fn hwnd_raw() -> isize {
        HOTKEY_HWND.load(Ordering::Relaxed)
    }

    fn apply_hotkeys(hwnd: HWND) {
        let desired = DESIRED.lock().expect("hotkey desired lock").clone();
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), HK_CAPTURE);
            let _ = UnregisterHotKey(Some(hwnd), HK_PEEK);
            if !desired.enabled {
                return;
            }
            if let Some(spec) = parse_hotkey(&desired.capture) {
                let _ = RegisterHotKey(
                    Some(hwnd),
                    HK_CAPTURE,
                    HOT_KEY_MODIFIERS(spec.mods) | MOD_NOREPEAT,
                    spec.vk,
                );
            }
            if let Some(spec) = parse_hotkey(&desired.peek) {
                let _ = RegisterHotKey(
                    Some(hwnd),
                    HK_PEEK,
                    HOT_KEY_MODIFIERS(spec.mods) | MOD_NOREPEAT,
                    spec.vk,
                );
            }
        }
    }

    fn apply_esc(hwnd: HWND) {
        let esc_active = DESIRED.lock().expect("hotkey desired lock").esc_active;
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), HK_ESC);
            if esc_active {
                let _ = RegisterHotKey(Some(hwnd), HK_ESC, MOD_NOREPEAT, VK_ESCAPE.0 as u32);
            }
        }
    }

    unsafe extern "system" fn hotkey_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_HOTKEY => {
                match wparam.0 as i32 {
                    HK_CAPTURE => super::super::on_hotkey_capture(),
                    HK_PEEK => super::super::on_hotkey_peek(),
                    HK_ESC => super::super::on_hotkey_esc(),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                super::super::on_display_change();
                LRESULT(0)
            }
            WM_APP_SYNC => {
                apply_hotkeys(hwnd);
                LRESULT(0)
            }
            WM_APP_ESC => {
                apply_esc(hwnd);
                LRESULT(0)
            }
            WM_APP_QUIT => unsafe {
                let _ = UnregisterHotKey(Some(hwnd), HK_CAPTURE);
                let _ = UnregisterHotKey(Some(hwnd), HK_PEEK);
                let _ = UnregisterHotKey(Some(hwnd), HK_ESC);
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            },
            WM_DESTROY => unsafe {
                HOTKEY_HWND.store(0, Ordering::Relaxed);
                PostQuitMessage(0);
                LRESULT(0)
            },
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn ensure_thread_hwnd() -> Option<isize> {
        let mut slot = THREAD.lock().expect("hotkey thread lock");
        if let Some(existing) = slot.as_ref() {
            return Some(existing.hwnd);
        }

        let (tx, rx) = mpsc::channel::<isize>();
        let Ok(join) = std::thread::Builder::new()
            .name("mumo-snapshot-hotkey".to_string())
            .spawn(move || unsafe {
                let Ok(module) = GetModuleHandleW(None) else {
                    let _ = tx.send(0);
                    return;
                };
                let class = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(hotkey_proc),
                    hInstance: module.into(),
                    lpszClassName: CLASS_NAME,
                    ..Default::default()
                };
                RegisterClassExW(&class);

                // Top-level hidden overlapped window (not HWND_MESSAGE) so WM_DISPLAYCHANGE arrives.
                let Ok(hwnd) = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    CLASS_NAME,
                    PCWSTR::null(),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(module.into()),
                    None,
                ) else {
                    let _ = tx.send(0);
                    return;
                };

                let raw = hwnd.0 as isize;
                HOTKEY_HWND.store(raw, Ordering::Relaxed);
                apply_hotkeys(hwnd);
                apply_esc(hwnd);
                let _ = tx.send(raw);

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
        else {
            return None;
        };

        let raw = rx.recv().ok().filter(|&h| h != 0);
        match raw {
            Some(hwnd) => {
                *slot = Some(HotkeyThread {
                    hwnd,
                    join: Some(join),
                });
                Some(hwnd)
            }
            None => {
                let _ = join.join();
                None
            }
        }
    }

    pub(crate) fn sync(enabled: bool, capture: &str, peek: &str) {
        {
            let mut desired = DESIRED.lock().expect("hotkey desired lock");
            desired.enabled = enabled;
            desired.capture = capture.to_string();
            desired.peek = peek.to_string();
        }
        let hwnd = if enabled {
            ensure_thread_hwnd()
        } else {
            THREAD
                .lock()
                .expect("hotkey thread lock")
                .as_ref()
                .map(|t| t.hwnd)
        };
        if let Some(raw) = hwnd {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw as *mut c_void)),
                    WM_APP_SYNC,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    pub(crate) fn set_esc_active(active: bool) {
        {
            let mut desired = DESIRED.lock().expect("hotkey desired lock");
            desired.esc_active = active;
        }
        let hwnd = if active {
            ensure_thread_hwnd()
        } else {
            THREAD
                .lock()
                .expect("hotkey thread lock")
                .as_ref()
                .map(|t| t.hwnd)
        };
        if let Some(raw) = hwnd {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw as *mut c_void)),
                    WM_APP_ESC,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    pub(crate) fn shutdown() {
        {
            let mut desired = DESIRED.lock().expect("hotkey desired lock");
            desired.enabled = false;
            desired.esc_active = false;
        }
        let thread = THREAD.lock().expect("hotkey thread lock").take();
        if let Some(mut t) = thread {
            if t.hwnd != 0 {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(t.hwnd as *mut c_void)),
                        WM_APP_QUIT,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            if let Some(join) = t.join.take() {
                let _ = join.join();
            }
        }
        HOTKEY_HWND.store(0, Ordering::Relaxed);
    }
}

#[cfg(not(windows))]
mod imp {
    pub(crate) fn sync(_enabled: bool, _capture: &str, _peek: &str) {}

    pub(crate) fn set_esc_active(_active: bool) {}

    pub(crate) fn shutdown() {}
}

#[cfg(windows)]
pub(crate) use imp::hwnd_raw;
pub(crate) use imp::{set_esc_active, shutdown, sync};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_global_hotkeys() {
        assert_eq!(
            parse_hotkey("Ctrl+Alt+T"),
            Some(HotkeySpec {
                mods: MOD_CONTROL_BIT | MOD_ALT_BIT,
                vk: b'T' as u32,
            })
        );
        assert_eq!(
            parse_hotkey("ctrl + alt + space"),
            Some(HotkeySpec {
                mods: MOD_CONTROL_BIT | MOD_ALT_BIT,
                vk: 0x20,
            })
        );
        assert_eq!(
            parse_hotkey("Shift+F12"),
            Some(HotkeySpec {
                mods: MOD_SHIFT_BIT,
                vk: 0x7B,
            })
        );
    }

    #[test]
    fn rejects_empty_or_invalid_hotkeys() {
        assert_eq!(parse_hotkey(""), None);
        assert_eq!(parse_hotkey("Ctrl+Alt"), None);
        assert_eq!(parse_hotkey("Ctrl+A+B"), None);
        assert_eq!(parse_hotkey("Ctrl+"), None);
    }
}
