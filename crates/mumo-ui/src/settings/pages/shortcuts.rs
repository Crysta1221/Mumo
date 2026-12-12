use crate::settings::{SettingsView, parts, text};
use gpui_kit::{AnyElement, IntoElement, ParentElement, Styled, div, px};
use mumo_core::storage::SettingsFile;

impl SettingsView {
    pub(in crate::settings) fn shortcuts(&self, settings: &SettingsFile) -> AnyElement {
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
        let groups: [(&str, &[(&str, &str)]); 4] = [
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
            (
                ui_text!("settings.shortcuts.global_snapshot"),
                &[
                    (
                        ui_text!("settings.shortcuts.translate_region"),
                        text(settings, "snapshotCaptureHotkey").unwrap_or("Ctrl+Alt+T"),
                    ),
                    (
                        ui_text!("settings.shortcuts.toggle_snapshot_view"),
                        text(settings, "snapshotPeekHotkey").unwrap_or("Ctrl+Alt+Space"),
                    ),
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
                        .child(crate::components::tooltip::keycaps(keys, false, &p)),
                );
            }
            list = list.child(parts::settings_group(
                parts::section_heading().child(parts::row_copy(title, None, &p)),
                card,
            ));
        }
        list.into_any_element()
    }
}
