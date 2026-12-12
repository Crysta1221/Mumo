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
    #[cfg(windows)]
    if let Some(ch) = token.chars().next()
        && token.len() == ch.len_utf8()
        && !ch.is_ascii_alphanumeric()
        && let Ok(code) = u16::try_from(ch)
    {
        // OEM virtual keys differ between layouts, including Japanese and US keyboards.
        let scan = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::VkKeyScanW(code) };
        if (0..=255).contains(&scan) {
            return Some(scan as u32);
        }
    }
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

    if let Some(digit) = lower.strip_prefix("num")
        && digit.len() == 1
        && let Ok(num) = digit.parse::<u32>()
    {
        return Some(0x60 + num);
    }

    match lower.as_str() {
        "nummultiply" => Some(0x6A),
        "numadd" => Some(0x6B),
        "numsubtract" => Some(0x6D),
        "numdecimal" => Some(0x6E),
        "numdivide" => Some(0x6F),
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
        "menu" => Some(0x5D),
        "back" => Some(0xA6),
        "forward" => Some(0xA7),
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
        GetKeyState, HOT_KEY_MODIFIERS, MAPVK_VK_TO_CHAR, MOD_NOREPEAT, MapVirtualKeyW,
        RegisterHotKey, UnregisterHotKey, VK_ESCAPE, VkKeyScanW,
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
    const HK_PROBE: i32 = 4;

    const WM_APP_SYNC: u32 = WM_APP + 1;
    const WM_APP_ESC: u32 = WM_APP + 2;
    const WM_APP_QUIT: u32 = WM_APP + 3;

    #[derive(Default, Clone)]
    struct DesiredState {
        enabled: bool,
        capture: String,
        peek: String,
        esc_active: bool,
        recording: bool,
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
        recording: false,
    });
    static THREAD: Mutex<Option<HotkeyThread>> = Mutex::new(None);
    static HOTKEY_HWND: AtomicIsize = AtomicIsize::new(0);
    static FAILED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    pub(crate) fn hwnd_raw() -> isize {
        HOTKEY_HWND.load(Ordering::Relaxed)
    }

    fn apply_hotkeys(hwnd: HWND) {
        let desired = DESIRED.lock().expect("hotkey desired lock").clone();
        let mut failed = Vec::new();
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), HK_CAPTURE);
            let _ = UnregisterHotKey(Some(hwnd), HK_PEEK);
            if desired.recording {
                return;
            }
            if desired.enabled {
                for (id, key) in [(HK_CAPTURE, desired.capture), (HK_PEEK, desired.peek)] {
                    if !parse_hotkey(&key).is_some_and(|spec| {
                        RegisterHotKey(
                            Some(hwnd),
                            id,
                            HOT_KEY_MODIFIERS(spec.mods) | MOD_NOREPEAT,
                            spec.vk,
                        )
                        .is_ok()
                    }) {
                        failed.push(key);
                    }
                }
            }
        }
        let mut previous = FAILED.lock().expect("hotkey failures lock");
        if !failed.is_empty()
            && failed != *previous
            && let Some(app) = super::super::ACTIVE.get()
        {
            let _ = app.send(super::super::UiEvent::ShortcutUnavailable(
                failed.join(", "),
            ));
        }
        *previous = failed;
    }

    fn apply_esc(hwnd: HWND) {
        let esc_active = {
            let desired = DESIRED.lock().expect("hotkey desired lock");
            desired.esc_active && !desired.recording
        };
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
                apply_esc(hwnd);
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

    /// Release Snapshot's own bindings while the settings button receives keyboard input.
    pub struct HotkeyRecording(());

    impl HotkeyRecording {
        pub fn begin() -> Self {
            set_recording(true);
            Self(())
        }

        /// GPUI reports characters for the keypad and folds Shift into punctuation.
        pub fn character_key(&self, key: &str) -> Option<(String, bool)> {
            let ch = key.chars().next()?;
            if key.len() != ch.len_utf8() || ch.is_ascii_alphabetic() {
                return None;
            }
            let keypad = match ch {
                '0'..='9' => Some(format!("Num{ch}")),
                '+' => Some("NumAdd".into()),
                '-' => Some("NumSubtract".into()),
                '*' => Some("NumMultiply".into()),
                '/' => Some("NumDivide".into()),
                '.' | ',' => Some("NumDecimal".into()),
                _ => None,
            };
            if let Some(name) = keypad
                && let Some(vk) = super::parse_vk(&name)
                && unsafe { GetKeyState(vk as i32) } < 0
            {
                return Some((name, false));
            }
            if ch.is_ascii_digit() {
                return None;
            }
            let scan = unsafe { VkKeyScanW(u16::try_from(ch).ok()?) };
            if scan < 0 {
                return None;
            }
            let vk = (scan & 0xff) as u32;
            let base = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) };
            let base = char::from_u32(base & 0xffff)?;
            let name = if base == '+' {
                "Plus".into()
            } else {
                base.to_string()
            };
            Some((name, scan & 0x100 != 0))
        }

        pub fn available(&self, candidate: &str, other: &str) -> bool {
            let Some(spec) = parse_hotkey(candidate) else {
                return false;
            };
            if Some(spec) == parse_hotkey(other) {
                return false;
            }
            // Probe on the UI thread before replacing a working shortcut.
            unsafe {
                RegisterHotKey(
                    None,
                    HK_PROBE,
                    HOT_KEY_MODIFIERS(spec.mods) | MOD_NOREPEAT,
                    spec.vk,
                )
                .is_ok()
                    && UnregisterHotKey(None, HK_PROBE).is_ok()
            }
        }
    }

    impl Drop for HotkeyRecording {
        fn drop(&mut self) {
            set_recording(false);
        }
    }

    fn set_recording(recording: bool) {
        DESIRED.lock().expect("hotkey desired lock").recording = recording;
        request_sync(false);
    }

    pub(crate) fn sync(enabled: bool, capture: &str, peek: &str) {
        {
            let mut desired = DESIRED.lock().expect("hotkey desired lock");
            desired.enabled = enabled;
            desired.capture = capture.to_string();
            desired.peek = peek.to_string();
        }
        request_sync(enabled);
    }

    fn request_sync(enabled: bool) {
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
pub use imp::HotkeyRecording;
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

    #[test]
    fn distinguishes_keypad_keys_from_the_main_keyboard() {
        assert_eq!(parse_hotkey("Num0").unwrap().vk, 0x60);
        assert_eq!(parse_hotkey("Ctrl+Num9").unwrap().vk, 0x69);
        assert_eq!(parse_hotkey("NumAdd").unwrap().vk, 0x6B);
        assert_ne!(parse_hotkey("Num1"), parse_hotkey("1"));
        assert_eq!(parse_hotkey("Num10"), None);
    }

    #[cfg(windows)]
    #[test]
    fn rejects_duplicates_even_with_aliases_or_reordered_modifiers() {
        let recording = HotkeyRecording::begin();
        assert!(!recording.available("Alt+Ctrl+Esc", "Control+Alt+Escape"));
        assert!(!recording.available("Ctrl+Alt+Space", "alt + ctrl + space"));
        assert!(!recording.available("Ctrl+Shift", "F1"));
    }
}
