use super::*;

#[test]
fn records_single_keys_and_modifier_combinations() {
    let mut key = Keystroke {
        key: "f8".into(),
        ..Default::default()
    };
    assert_eq!(shortcut_name(&key, None), "F8");
    key.modifiers.control = true;
    key.modifiers.alt = true;
    key.key = "space".into();
    assert_eq!(shortcut_name(&key, None), "Ctrl+Alt+Space");
    key.modifiers.shift = true;
    key.key = "t".into();
    assert_eq!(shortcut_name(&key, None), "Ctrl+Alt+Shift+T");
    key.modifiers.platform = true;
    key.key = "pageup".into();
    assert_eq!(shortcut_name(&key, None), "Ctrl+Alt+Shift+Win+PageUp");
}

#[test]
fn preserves_shift_when_the_platform_reports_a_symbol() {
    let mut key = Keystroke::default();
    key.modifiers.control = true;
    key.key = "!".into();
    assert_eq!(
        shortcut_name(&key, Some(("1".into(), true))),
        "Ctrl+Shift+1"
    );
    key.key = "+".into();
    assert_eq!(
        shortcut_name(&key, Some(("=".into(), true))),
        "Ctrl+Shift+="
    );
}
