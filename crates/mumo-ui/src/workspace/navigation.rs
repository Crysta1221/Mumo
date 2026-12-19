use super::{SIDEBAR_BREAKPOINT, Workspace, dialog};
use crate::settings::SettingsSection;
use gpui_kit::{Context, Focusable as _, Keystroke, Window, px};
use mumo_core::storage::Mode;
use std::time::{Duration, Instant};

impl Workspace {
    pub(super) fn shortcuts(
        &mut self,
        keys: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if keys.key == "escape"
            && self
                .dialog
                .as_ref()
                .is_some_and(|dialog| dialog.is_confirmation())
        {
            self.close_dialog(window, cx);
            return true;
        }
        if self.onboarding_view.is_some()
            || self.composer.read(cx).is_composing(cx)
            || self
                .settings_view
                .as_ref()
                .is_some_and(|view| view.read(cx).is_open())
            || self.dialog.is_some()
            || self.open_document.is_some()
            || self.open_text.is_some()
        {
            return false;
        }
        if keys.key == "escape"
            && self
                .history_rename
                .as_ref()
                .is_some_and(|rename| rename.input.focus_handle(cx).is_focused(window))
        {
            if self
                .history_rename
                .as_ref()
                .is_some_and(|rename| rename.input.read(cx).is_composing())
            {
                return false;
            }
            self.finish_history_rename(false, true, window, cx);
            return true;
        }
        if self.sidebar_sheet_open && window.viewport_size().width < px(SIDEBAR_BREAKPOINT) {
            let close_shortcut = keys.key == "escape"
                || (keys.key == "b"
                    && keys.modifiers.control
                    && !keys.modifiers.alt
                    && !keys.modifiers.shift);
            if close_shortcut {
                self.close_sidebar_sheet(window, cx);
            }
            return close_shortcut;
        }
        if let Some(chat) = &self.quiz_chat {
            if chat.composing(cx) {
                return false;
            }
            if keys.key == "escape" {
                self.close_quiz_chat(window, cx);
                return true;
            }
            if keys.modifiers.control && matches!(keys.key.as_str(), "1" | "2" | "3") {
                return true;
            }
        }
        if keys.key == "escape" && self.quote.take().is_some() {
            self.quote_origin_target = None;
            self.refresh_composer(window, cx);
            return true;
        }
        if !keys.modifiers.control || keys.modifiers.alt || keys.modifiers.shift {
            return false;
        }
        match keys.key.as_str() {
            "b" => self.toggle_sidebar(window, cx),
            "n" => self.new_session(window, cx),
            "k" => self.open_dialog(dialog::Page::Search, window, cx),
            "," => self.open_settings(SettingsSection::General, window, cx),
            "1" => self.switch_mode(Mode::Translate, window, cx),
            "2" => self.switch_mode(Mode::Talk, window, cx),
            "3" => self.switch_mode(Mode::Learn, window, cx),
            _ => return false,
        }
        true
    }

    pub(super) fn open_settings(
        &mut self,
        section: SettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = &self.settings_view {
            view.update(cx, |view, cx| view.open(section, window, cx));
        } else {
            self.show_error(
                ui_text!("workspace.navigation.settings.settings_file_load"),
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn open_add_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = &self.settings_view {
            view.update(cx, |view, cx| view.open_add_provider(window, cx));
        } else {
            self.show_error(
                ui_text!("workspace.navigation.settings.settings_file_load"),
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn open_provider_settings(
        &mut self,
        provider_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = &self.settings_view {
            view.update(cx, |view, cx| view.open_provider(provider_id, window, cx));
        } else {
            self.show_error(
                ui_text!("workspace.navigation.settings.settings_file_load"),
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn open_dialog(
        &mut self,
        page: dialog::Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dialog = Some(dialog::Dialog::open_for_workspace(page, window, cx));
        cx.notify();
    }

    pub(super) fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.dialog.take() {
            let closed_at = Instant::now();
            self.closing_dialog = Some((dialog, closed_at));
            let timer = cx.background_executor().clone();
            cx.spawn(async move |weak, cx| {
                timer
                    .timer(crate::components::dialog::EXIT_DURATION + Duration::from_millis(32))
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    if this
                        .closing_dialog
                        .as_ref()
                        .is_some_and(|(_, at)| *at == closed_at)
                    {
                        this.closing_dialog = None;
                        cx.notify();
                    }
                });
            })
            .detach();
            self.focus_composer(window, cx);
            cx.notify();
        }
    }
}
