use crate::{
    components::tooltip::keycaps,
    settings::{SettingsView, parts, text},
};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, div, px};
use mumo_core::storage::SettingsFile;

#[cfg(windows)]
use {
    crate::{
        components::{ButtonSize, ButtonVariant, mumo_button},
        settings::SettingsChange,
    },
    gpui_kit::{InteractiveElement, Keystroke, Subscription, Window, rgb},
    mumo_core::snapshot::HotkeyRecording,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shortcut {
    Capture,
    Peek,
}

impl Shortcut {
    fn id(self) -> &'static str {
        match self {
            Self::Capture => "snapshotCaptureHotkey",
            Self::Peek => "snapshotPeekHotkey",
        }
    }

    fn keys(self, settings: &SettingsFile) -> &str {
        text(settings, self.id()).unwrap_or(match self {
            Self::Capture => "Ctrl+Alt+T",
            Self::Peek => "Ctrl+Alt+Space",
        })
    }
}

#[cfg(windows)]
pub(in crate::settings) struct Recording {
    shortcut: Shortcut,
    hotkeys: HotkeyRecording,
    _subscriptions: [Subscription; 3],
}

impl SettingsView {
    pub(in crate::settings) fn shortcuts(
        &self,
        settings: &SettingsFile,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut list = div().flex().flex_col().gap(px(24.));
        let send = if settings.enter_to_send {
            "Enter"
        } else {
            "Ctrl+Enter"
        };
        let conversation_keys: &[(&str, &str)] = if settings.enter_to_send {
            &[
                (ui_text!("settings.shortcuts.send"), send),
                (ui_text!("settings.shortcuts.newline"), "Shift+Enter"),
            ]
        } else {
            &[(ui_text!("settings.shortcuts.send"), send)]
        };
        let groups: [(&str, &[(&str, &str)]); 3] = [
            (
                ui_text!("settings.shortcuts.conversation"),
                conversation_keys,
            ),
            (
                ui_text!("settings.shortcuts.navigation"),
                &[
                    (ui_text!("settings.shortcuts.new_translation"), "Ctrl+N"),
                    (ui_text!("common.search"), "Ctrl+K"),
                    (ui_text!("settings.shortcuts.toggle_sidebar"), "Ctrl+B"),
                    (ui_text!("common.settings"), "Ctrl+,"),
                ],
            ),
            (
                ui_text!("settings.shortcuts.mode_switching"),
                &[
                    (ui_text!("settings.shortcuts.translate_mode"), "Ctrl+1"),
                    (ui_text!("settings.shortcuts.talk_mode"), "Ctrl+2"),
                    (ui_text!("settings.shortcuts.learn_mode"), "Ctrl+3"),
                ],
            ),
        ];
        for (title, rows) in groups {
            let mut card = parts::group_surface(&p);
            for (index, &(label, key)) in rows.iter().enumerate() {
                let keys = key.split('+').map(str::trim);
                card = card.child(
                    parts::group_row(&p, index > 0)
                        .min_h(px(48.))
                        .py(px(8.))
                        .child(parts::row_copy(label, None, &p))
                        .child(keycaps(keys, false, &p)),
                );
            }
            list = list.child(parts::settings_group(
                parts::section_heading().child(parts::row_copy(title, None, &p)),
                card,
            ));
        }

        let mut card = parts::group_surface(&p);
        for (shortcut, label) in [
            (
                Shortcut::Capture,
                ui_text!("settings.shortcuts.translate_region"),
            ),
            (
                Shortcut::Peek,
                ui_text!("settings.shortcuts.toggle_snapshot_view"),
            ),
        ] {
            let keys = shortcut.keys(settings);
            let control = keycaps(keys.split('+').map(str::trim), false, &p);
            #[cfg(windows)]
            let control = {
                let recording = self
                    .shortcut_recording
                    .as_ref()
                    .is_some_and(|r| r.shortcut == shortcut);
                let button = mumo_button(shortcut.id(), ButtonVariant::Outline, ButtonSize::Sm, &p)
                    .on_click(_cx.listener(move |this, _, window, cx| {
                        this.toggle_recording(shortcut, window, cx);
                    }));
                if recording {
                    let prompt = ui_text!("settings.shortcuts.recording");
                    button
                        .border_color(rgb(p.ring.rgb()))
                        .text_size(px(12.))
                        .accessibility_label(prompt)
                        .child(prompt)
                        .on_mouse_down_out(_cx.listener(|this, _, _, cx| this.stop_recording(cx)))
                } else {
                    button
                        .accessibility_label(ui_fmt!(
                            "settings.shortcuts.edit",
                            action = label,
                            keys = keys
                        ))
                        .child(control)
                }
            };
            card = card.child(
                parts::group_row(&p, shortcut == Shortcut::Peek)
                    .min_h(px(48.))
                    .py(px(8.))
                    .flex_wrap()
                    .child(parts::row_copy(label, None, &p).min_w(px(110.)))
                    .child(control),
            );
        }
        list.child(parts::settings_group(
            parts::section_heading().child(parts::row_copy(
                ui_text!("settings.shortcuts.global_snapshot"),
                None,
                &p,
            )),
            card,
        ))
        .into_any_element()
    }
}

#[cfg(windows)]
impl SettingsView {
    fn stop_recording(&mut self, cx: &mut Context<Self>) {
        self.shortcut_recording = None;
        cx.notify();
    }

    fn toggle_recording(
        &mut self,
        shortcut: Shortcut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .shortcut_recording
            .take()
            .is_some_and(|r| r.shortcut == shortcut)
        {
            cx.notify();
            return;
        }
        let Some(focus) = window.focused(cx) else {
            return;
        };
        let blur = cx.on_blur(&focus, window, |this, _, cx| this.stop_recording(cx));
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.stop_recording(cx);
            }
        });
        // Intercept before GPUI resolves bindings such as Escape and Tab.
        let view = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if focus.is_focused(window) {
                window.prevent_default();
                cx.stop_propagation();
                let _ = view.update(cx, |this, cx| this.record_key(&event.keystroke, cx));
            }
        });
        self.shortcut_recording = Some(Recording {
            shortcut,
            hotkeys: HotkeyRecording::begin(),
            _subscriptions: [blur, activation, keys],
        });
        cx.notify();
    }

    fn record_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) {
        let Some(recording) = &self.shortcut_recording else {
            return;
        };
        if matches!(
            key.key.as_str(),
            "control" | "alt" | "shift" | "platform" | "function"
        ) {
            return;
        }
        if key.key == "escape" && key.modifiers == Default::default() {
            self.stop_recording(cx);
            return;
        }
        let shortcut = recording.shortcut;
        let other = match shortcut {
            Shortcut::Capture => Shortcut::Peek,
            Shortcut::Peek => Shortcut::Capture,
        };
        let candidate = shortcut_name(key, recording.hotkeys.character_key(&key.key));
        let settings = self.store.snapshot();
        if candidate == shortcut.keys(&settings) {
            self.stop_recording(cx);
            return;
        }
        if !recording
            .hotkeys
            .available(&candidate, other.keys(&settings))
        {
            self.error(ui_text!("settings.shortcuts.unavailable"), cx);
            return;
        }
        self.set_extra(SettingsChange::Snapshot, shortcut.id(), candidate, cx);
        self.stop_recording(cx);
    }
}

#[cfg(windows)]
fn shortcut_name(key: &Keystroke, character: Option<(String, bool)>) -> String {
    let mut mods = key.modifiers;
    let name = match character {
        Some((name, shifted)) => {
            mods.shift |= shifted;
            name
        }
        None => match key.key.as_str() {
            "pageup" => "PageUp".into(),
            "pagedown" => "PageDown".into(),
            "escape" => "Esc".into(),
            _ => {
                let mut name = key.key.clone();
                if let Some(first) = name.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                name
            }
        },
    };
    let mut tokens = Vec::new();
    for (pressed, label) in [
        (mods.control, "Ctrl"),
        (mods.alt, "Alt"),
        (mods.shift, "Shift"),
        (mods.platform, "Win"),
    ] {
        if pressed {
            tokens.push(label);
        }
    }
    tokens.push(&name);
    tokens.join("+")
}

#[cfg(all(test, windows))]
mod tests {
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
}
