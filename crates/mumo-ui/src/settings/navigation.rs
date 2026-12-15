//! Settings lifecycle and navigation guards.

use std::time::{Duration, Instant};

use gpui_kit::{
    App, Context, Entity, Focusable, ScrollHandle, Subscription, Window, base::input::InputState,
    px,
};

use crate::components::local_models;

use super::{SettingsEvent, SettingsSection, SettingsView};

impl SettingsView {
    pub fn open(&mut self, section: SettingsSection, window: &mut Window, cx: &mut Context<Self>) {
        self.open_section(section, window, cx);
    }

    fn open_section(
        &mut self,
        section: SettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.navigation_blocked(window, cx) {
            return false;
        }
        if !self.opened {
            self.ime_keys = Some(Self::observe_ime_escape(cx));
            self.init_settings_search(window, cx);
            self.restore = window.focused(cx);
            self.layer = None;
            self.layer_started_at = None;
        }
        self.opened = true;
        self.closing_at = None;
        let start_in_detail = section != SettingsSection::General;
        self.enter_section(section, start_in_detail, window, cx);
        self.focus.focus(window, cx);
        true
    }

    /// Opens Settings directly to a specific saved provider's editor (for example, to re-authenticate).
    pub fn open_provider(
        &mut self,
        provider_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.open_section(SettingsSection::Providers, window, cx) {
            return;
        }
        let store = mumo_core::storage::ProviderStore::new(&self.paths);
        if let Ok(file) = store.load(provider_id) {
            self.open_provider_editor(Some(file), None, window, cx);
        }
    }

    /// Opens Settings directly to the new-connection chooser in Providers.
    pub fn open_add_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open_section(SettingsSection::Providers, window, cx) {
            return;
        }
        self.providers.choosing_preset = true;
        self.providers.other_presets_open = true;
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.opened
    }

    pub(super) fn navigate(
        &mut self,
        section: SettingsSection,
        detail: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.navigation_blocked(window, cx) {
            return false;
        }
        self.enter_section(section, detail, window, cx);
        true
    }

    fn enter_section(
        &mut self,
        section: SettingsSection,
        detail: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_confirmation(cx);
        self.search_item = None;
        #[cfg(windows)]
        self.shortcut_recording.take();
        // A fresh visit picks up external edits and localized model labels. Role changes
        // inside the Models page only read current pins and reuse the loaded catalog.
        self.providers.invalidate_catalog();
        self.active = section;
        self.narrow_detail = detail;
        if detail && window.viewport_size().width < px(768.) {
            self.focus.focus(window, cx);
        }
        self.dialog_prompt = None;
        self.scroll = ScrollHandle::new();
        self.form = None;
        self.local_models_open = false;
        self.providers.choosing_preset = false;
        self.providers.other_presets_open = true;
        self.providers.editor = None;
        if let Some(st) = &mut self.speech_state {
            st.editor = None;
        }
        self.cancel_theme_refresh(cx);
        if let Some(st) = &mut self.appearance {
            st.theme_page_open = false;
            st.editor = None;
            st.clear_import();
        }
        self.model_pickers = None;
        self.glossary_search = None;
        self.glossary_events = None;
        self.style_editor = None;
        match section {
            SettingsSection::Providers | SettingsSection::Models => {
                if section == SettingsSection::Models {
                    self.begin_models(window, cx);
                }
                self.request_settings_catalog(cx);
            }
            SettingsSection::Speech => self.refresh_speech_catalogs(None, cx),
            SettingsSection::Snapshot => self.load_ocr_status(cx),
            SettingsSection::Glossary => self.begin_glossary(window, cx),
            SettingsSection::About => self.begin_about(cx),
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.navigation_blocked(window, cx) {
            return;
        }
        #[cfg(windows)]
        self.shortcut_recording.take();
        self.cancel_theme_refresh(cx);
        self.opened = false;
        self.ime_keys = None;
        self.toast = None;
        let closed_at = Instant::now();
        self.closing_at = Some(closed_at);
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.closing_at != Some(closed_at) {
                    return;
                }
                this.closing_at = None;
                this.form = None;
                this.dialog_prompt = None;
                this.about = None;
                this.providers.editor = None;
                this.providers.invalidate_catalog();
                this.style_editor = None;
                if let Some(speech) = &mut this.speech_state {
                    speech.editor = None;
                }
                if let Some(appearance) = &mut this.appearance {
                    appearance.theme_page_open = false;
                    appearance.editor = None;
                    appearance.deleting_theme = None;
                    appearance.clear_import();
                }
                cx.notify();
            });
        })
        .detach();
        if let Some(focus) = self.restore.take() {
            focus.focus(window, cx);
        }
        cx.emit(SettingsEvent::Closed);
        cx.notify();
    }

    fn dismiss_confirmation(&mut self, cx: &mut Context<Self>) -> bool {
        if self.local_models_open
            && let Some(state) = &mut self.local_models
        {
            if state.dismiss(cx) {
                return true;
            }
            if state.deleting.take().is_some() {
                return true;
            }
        }
        match self.active {
            SettingsSection::Providers => self.dismiss_provider_confirmation(),
            SettingsSection::Speech => self.dismiss_speech_confirmation(),
            SettingsSection::Snapshot => self.dismiss_snapshot_dialog(),
            SettingsSection::Appearance => self
                .appearance
                .as_mut()
                .is_some_and(|state| state.deleting_theme.take().is_some()),
            _ => false,
        }
    }

    pub(super) fn editor_busy(&self) -> bool {
        self.providers
            .editor
            .as_ref()
            .is_some_and(|editor| editor.busy)
            || self
                .speech_state
                .as_ref()
                .and_then(|state| state.editor.as_ref())
                .is_some_and(|editor| editor.saving)
            || (self.local_models_open
                && self
                    .local_models
                    .as_ref()
                    .is_some_and(local_models::LocalModelsState::is_busy))
    }

    fn observe_ime_escape(cx: &mut Context<Self>) -> Subscription {
        let view = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            if event.keystroke.key == "escape"
                && let Some(view) = view.upgrade()
                && view.read(cx).is_composing(window, cx)
            {
                // GPUI can clear the marked text and propagate Escape to the panel
                // in the same dispatch. Let the input handle it without navigating.
                view.update(cx, |view, _| view.ime_escape = true);
                let view = view.downgrade();
                cx.defer(move |cx| {
                    let _ = view.update(cx, |view, _| view.ime_escape = false);
                });
            }
        })
    }

    fn navigation_blocked(&self, window: &Window, cx: &App) -> bool {
        self.opened && (self.ime_escape || self.editor_busy() || self.is_composing(window, cx))
    }

    fn is_composing(&self, window: &Window, cx: &App) -> bool {
        let composing = |field: &Entity<InputState>| {
            let state = field.read(cx);
            // A blurred input can retain a marked range after the IME loses focus.
            state.is_composing() && state.focus_handle(cx).is_focused(window)
        };
        self.search_input
            .iter()
            .chain(&self.glossary_search)
            .any(composing)
            || self
                .form
                .as_ref()
                .is_some_and(|form| form.fields.iter().any(composing))
            || self
                .style_editor
                .as_ref()
                .is_some_and(|editor| editor.is_composing(window, cx))
            || self
                .appearance
                .as_ref()
                .is_some_and(|state| state.is_composing(composing))
            || self.providers.editor.as_ref().is_some_and(|editor| {
                [
                    &editor.name_input,
                    &editor.url_input,
                    editor.key_input.field(),
                    &editor.model_search,
                    &editor.manual_model_input,
                ]
                .into_iter()
                .chain(editor.options.inputs())
                .any(composing)
            })
            || self.speech_state.as_ref().is_some_and(|speech| {
                speech
                    .manual_voice_inputs
                    .values()
                    .chain(speech.sample_inputs.values())
                    .any(composing)
                    || speech.editor.as_ref().is_some_and(|editor| {
                        [
                            &editor.name_input,
                            &editor.url_input,
                            &editor.model_input,
                            editor.key_input.field(),
                        ]
                        .into_iter()
                        .any(composing)
                    })
            })
            || (self.local_models_open
                && self
                    .local_models
                    .as_ref()
                    .is_some_and(|state| composing(&state.repo_input)))
    }

    pub(super) fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.navigation_blocked(window, cx)
            || self.back_theme_import(window, cx)
            || self.cancel_theme_refresh(cx)
        {
            return;
        }
        if self.dialog_prompt.take().is_some() || self.dismiss_confirmation(cx) {
            cx.notify();
        } else if self.local_models_open {
            self.close_local_models(window, cx);
        } else if self.providers.editor.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        } else if self.providers.choosing_preset {
            self.providers.choosing_preset = false;
            self.focus.focus(window, cx);
            cx.notify();
        } else if self
            .speech_state
            .as_mut()
            .is_some_and(|state| state.editor.take().is_some())
        {
            self.focus.focus(window, cx);
            cx.notify();
        } else if self.appearance.as_ref().is_some_and(|s| s.editor.is_some()) {
            if let Some(s) = &mut self.appearance {
                s.editor = None;
            }
            self.focus.focus(window, cx);
            cx.notify();
        } else if self
            .appearance
            .as_mut()
            .is_some_and(|state| std::mem::take(&mut state.theme_page_open))
        {
            self.focus.focus(window, cx);
            cx.notify();
        } else if self.style_editor.is_some() {
            self.close_style_editor(window, cx);
        } else if self.form.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        } else if window.viewport_size().width < px(768.) && self.narrow_detail {
            self.narrow_detail = false;
            self.focus.focus(window, cx);
            cx.notify();
        } else {
            self.close(window, cx);
        }
    }
}
