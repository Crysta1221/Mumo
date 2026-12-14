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
