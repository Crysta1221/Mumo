mod items;
mod pages;
mod panel;
pub(crate) mod parts;
mod search;
mod section;

pub(crate) use pages::appearance::{Swatch, ThemeSwatches, mode_preview, theme_palette};
pub(crate) use pages::providers::{
    OTHER_PRESETS, PRIMARY_PRESETS, ProviderPreset, api_key_guide, format_byok_error,
    has_chatgpt_oauth_provider, mark_chatgpt_welcome, render_chatgpt_welcome,
    render_api_key_guide, render_chatgpt_sign_in_button,
    render_chatgpt_usage_banner, require_models, requires_api_key,
};
pub(crate) use pages::providers::local_models::{
    LocalDownloadProgress, LocalPickerCallbacks, RECOMMENDED_LOCAL_MODELS, preferred_variant_file,
    render_download_progress, render_repository_picker,
};
pub(crate) use pages::snapshot::snapshot_download_details;
use pages::{about, appearance, providers, providers::local_models, snapshot, speech};
pub use section::SettingsSection;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, InteractiveElement, IntoElement, KeyBinding, ParentElement,
    ScrollHandle, SharedString, Styled, Subscription, Window, actions,
    base::{
        Button, Scrollbar,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    paths::AppPaths,
    snapshot::{Snapshot, models::OcrStatus},
    storage::{SettingsFile, SettingsStore},
    theme::{ColorScheme, ThemePalette, space_palette},
    updater::AvailableUpdate,
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, ToastMessage, ToastTone, mumo_button, mumo_icon_button,
        with_tooltip,
    },
    motion::{hover_bg, rgba_alpha},
    speech_controller::SpeechController,
};

actions!(mumo_settings, [BackSettingsLayer]);

pub fn register_settings_bindings(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "escape",
        BackSettingsLayer,
        Some("MumoSettings"),
    )]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsChange {
    General,
    Theme,
    Providers,
    Models,
    Speech,
    Snapshot,
    Glossary,
    Styles,
}

pub enum SettingsEvent {
    Changed(SettingsChange),
    ThemePreviewChanged,
    Closed,
}

struct Form {
    glossary_id: Option<String>,
    fields: Vec<Entity<InputState>>,
}

use snapshot::SnapshotUiState;

type ConfirmAction = Box<dyn FnOnce(&mut SettingsView, &mut Context<SettingsView>)>;

pub struct SettingsView {
    paths: AppPaths,
    store: Arc<SettingsStore>,
    runtime: tokio::runtime::Handle,
    snapshot: Option<Snapshot>,
    speech: Option<Entity<SpeechController>>,
    speech_state: Option<speech::SpeechState>,
    active: SettingsSection,
    opened: bool,
    narrow_detail: bool,
    layer: Option<(SettingsSection, u8)>,
    layer_started_at: Option<Instant>,
    closing_at: Option<Instant>,
    nav_scroll: ScrollHandle,
    search_input: Option<Entity<InputState>>,
    search_item: Option<&'static str>,
    focus: FocusHandle,
    confirmation_focus: FocusHandle,
    confirmation_open: bool,
    restore: Option<FocusHandle>,
    palette: ThemePalette,
    scheme: ColorScheme,
    scroll: ScrollHandle,
    form: Option<Form>,
    ocr: Option<OcrStatus>,
    snapshot_ui: SnapshotUiState,
    #[cfg(windows)]
    shortcut_recording: Option<pages::shortcuts::Recording>,
    toast: Option<ToastMessage>,
    toast_seq: u64,
    appearance: Option<appearance::AppearanceState>,
    providers: providers::ProvidersState,
    local_models: Option<local_models::LocalModelsState>,
    local_models_open: bool,
    about: Option<about::AboutState>,
    about_busy: bool,
    about_update: Option<AvailableUpdate>,
    model_pickers: Option<[Entity<crate::components::ListPopoverList>; 4]>,
    models_overrides_open: bool,
    glossary_search: Option<Entity<InputState>>,
    glossary_events: Option<Subscription>,
    style_editor: Option<pages::styles::StyleEditor>,
    dialog_prompt: Option<(&'static str, ConfirmAction)>,
    locale: &'static str,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

impl SettingsView {
    pub fn new(
        paths: AppPaths,
        store: Arc<SettingsStore>,
        runtime: tokio::runtime::Handle,
        snapshot: Option<Snapshot>,
        cx: &mut Context<Self>,
    ) -> Self {
        let view = Self {
            paths,
            store,
            runtime,
            snapshot,
            speech: None,
            speech_state: None,
            active: SettingsSection::General,
            opened: false,
            narrow_detail: false,
            layer: None,
            layer_started_at: None,
            closing_at: None,
            nav_scroll: ScrollHandle::new(),
            search_input: None,
            search_item: None,
            focus: cx.focus_handle(),
            confirmation_focus: cx.focus_handle(),
            confirmation_open: false,
            restore: None,
            palette: space_palette(ColorScheme::Light),
            scheme: ColorScheme::Light,
            scroll: ScrollHandle::new(),
            form: None,
            ocr: None,
            snapshot_ui: SnapshotUiState::default(),
            #[cfg(windows)]
            shortcut_recording: None,
            toast: None,
            toast_seq: 0,
            appearance: None,
            providers: providers::ProvidersState::new(),
            local_models: None,
            local_models_open: false,
            about: None,
            about_busy: false,
            about_update: None,
            model_pickers: None,
            models_overrides_open: false,
            glossary_search: None,
            glossary_events: None,
            style_editor: None,
            dialog_prompt: None,
            locale: crate::i18n::current_locale_id(),
        };
        if about::auto_check_enabled(&view.store.snapshot()) {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(5))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if about::auto_check_enabled(&this.store.snapshot()) {
                        this.check_updates_quietly(cx);
                    }
                });
            })
            .detach();
        }
        view
    }

    pub fn set_speech_controller(
        &mut self,
        controller: Entity<SpeechController>,
        cx: &mut Context<Self>,
    ) {
        self.speech = Some(controller);
        cx.notify();
    }

    pub fn open(&mut self, section: SettingsSection, window: &mut Window, cx: &mut Context<Self>) {
        if !self.opened {
            self.init_settings_search(window, cx);
            self.restore = window.focused(cx);
            self.layer = None;
            self.layer_started_at = None;
        }
        self.opened = true;
        self.closing_at = None;
        let start_in_detail = section != SettingsSection::General;
        self.navigate(section, start_in_detail, window, cx);
        self.focus.focus(window, cx);
    }

    /// Opens Settings directly to a specific saved provider's editor (for example, to re-authenticate).
    pub fn open_provider(
        &mut self,
        provider_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(SettingsSection::Providers, window, cx);
        let store = mumo_core::storage::ProviderStore::new(&self.paths);
        if let Ok(file) = store.load(provider_id) {
            self.open_provider_editor(Some(file), None, window, cx);
        }
    }

    /// Opens Settings directly to the new-connection chooser in Providers.
    pub fn open_add_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open(SettingsSection::Providers, window, cx);
        self.providers.choosing_preset = true;
        self.providers.other_presets_open = true;
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.opened
    }

    pub(super) fn sync_locale_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = crate::i18n::current_locale_id();
        if self.locale == current {
            return;
        }
        self.locale = current;

        if let Some(input) = &self.search_input {
            let label = ui_text!("settings.navigation.search");
            input.update(cx, |state, cx| {
                state.set_placeholder(label, window, cx);
                state.set_accessibility(
                    gpui_kit::base::input::InputAccessibility::new(None)
                        .with_label(Some(label.into())),
                );
            });
        }
        if let Some(input) = &self.glossary_search {
            input.update(cx, |state, cx| {
                state.set_placeholder(
                    ui_text!("settings.glossary.begin_glossary.placeholder"),
                    window,
                    cx,
                );
            });
        }
        if let Some(appearance) = &self.appearance {
            let label = ui_text!("settings.appearance.category.search");
            appearance.theme_filter.update(cx, |state, cx| {
                state.set_placeholder(label, window, cx);
                state.set_accessibility(
                    gpui_kit::base::input::InputAccessibility::new(None)
                        .with_label(Some(label.into())),
                );
            });
        }
        if let Some(pickers) = &self.model_pickers {
            for picker in pickers {
                picker.update(cx, |list, cx| {
                    list.set_search_title(ui_text!("settings.models.model"), window, cx);
                    list.set_empty_label(ui_text!("common.no_results"));
                });
            }
        }
        if let Some(speech) = &self.speech_state {
            speech.add_conn_list.update(cx, |list, cx| {
                list.set_search_title(ui_text!("settings.speech.new.label"), window, cx);
                list.set_empty_label(ui_text!("common.no_results"));
            });
            speech.add_lang_list.update(cx, |list, cx| {
                list.set_search_title(ui_text!("settings.speech.new.language"), window, cx);
                list.set_empty_label(ui_text!("common.no_results"));
            });
            for list in speech.row_voice_lists.values() {
                list.update(cx, |list, cx| {
                    list.set_search_title(ui_text!("settings.speech.voice"), window, cx);
                    list.set_empty_label(ui_text!("common.no_results"));
                });
            }
            for input in speech.manual_voice_inputs.values() {
                input.update(cx, |state, cx| {
                    state.set_placeholder(
                        ui_text!("settings.speech.ensure_language_widgets.voice_input"),
                        window,
                        cx,
                    );
                });
            }
            for input in speech.sample_inputs.values() {
                input.update(cx, |state, cx| {
                    state.set_placeholder(
                        ui_text!("settings.speech.sample_text_placeholder"),
                        window,
                        cx,
                    );
                });
            }
        }
    }

    pub fn set_palette(
        &mut self,
        palette: ThemePalette,
        scheme: ColorScheme,
        cx: &mut Context<Self>,
    ) {
        self.palette = palette;
        self.scheme = scheme;
        cx.notify();
    }

    fn navigate(
        &mut self,
        section: SettingsSection,
        detail: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_confirmation();
        self.search_item = None;
        #[cfg(windows)]
        self.shortcut_recording.take();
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
            SettingsSection::Providers => self.refresh_key_presence(cx),
            SettingsSection::Snapshot => self.load_ocr_status(cx),
            SettingsSection::Models => self.begin_models(window, cx),
            SettingsSection::Glossary => self.begin_glossary(window, cx),
            SettingsSection::About => self.begin_about(cx),
            _ => {}
        }
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(windows)]
        self.shortcut_recording.take();
        self.cancel_theme_refresh(cx);
        self.opened = false;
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

    fn dismiss_confirmation(&mut self) -> bool {
        if self.local_models_open
            && let Some(state) = &mut self.local_models
            && state.deleting.is_some()
        {
            if !state.inspecting && state.downloading.is_none() {
                state.deleting = None;
            }
            return true;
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

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.back_theme_import(window, cx) || self.cancel_theme_refresh(cx) {
            return;
        }
        let composing = self
            .search_input
            .as_ref()
            .is_some_and(|input| input.read(cx).is_composing())
            || self.form.as_ref().is_some_and(|form| {
                form.fields
                    .iter()
                    .any(|field| field.read(cx).is_composing())
            })
            || self
                .style_editor
                .as_ref()
                .is_some_and(|editor| editor.is_composing(cx))
            || self
                .glossary_search
                .as_ref()
                .is_some_and(|field| field.read(cx).is_composing())
            || self.appearance.as_ref().is_some_and(|state| {
                state.theme_page_open && state.theme_filter.read(cx).is_composing()
            });
        if composing {
            return;
        }
        if self.dialog_prompt.take().is_some() || self.dismiss_confirmation() {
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
            .as_ref()
            .is_some_and(|s| s.editor.is_some())
        {
            if let Some(s) = &mut self.speech_state {
                s.editor = None;
            }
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

    fn change(
        &mut self,
        kind: SettingsChange,
        change: impl FnOnce(&mut SettingsFile),
        cx: &mut Context<Self>,
    ) -> bool {
        if let Err(error) = self.store.patch(change) {
            self.error(
                ui_fmt!("settings.navigation.change.settings_save_error",
                    error = error
                ),
                cx,
            );
            return false;
        }
        cx.emit(SettingsEvent::Changed(kind));
        cx.notify();
        true
    }

    fn set_extra(
        &mut self,
        kind: SettingsChange,
        key: &'static str,
        value: impl Into<Value>,
        cx: &mut Context<Self>,
    ) {
        self.change(
            kind,
            |settings| {
                settings.extra.insert(key.into(), value.into());
            },
            cx,
        );
    }

    pub(crate) fn error(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let msg = text.into();
        self.push_toast(ToastTone::Error, msg, Duration::from_secs(6), cx);
        cx.notify();
    }

    fn status(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let msg = text.into();
        self.push_toast(ToastTone::Success, msg, Duration::from_millis(4500), cx);
        cx.notify();
    }

    fn push_toast(&mut self, tone: ToastTone, text: String, ttl: Duration, cx: &mut Context<Self>) {
        self.toast_seq += 1;
        let id = self.toast_seq;
        self.toast = Some(ToastMessage {
            id,
            tone,
            text,
            title: None,
        });
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(ttl).await;
            let _ = weak.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|t| t.id == id) {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn confirm(
        &mut self,
        message: &'static str,
        action: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.dialog_prompt = Some((message, Box::new(action)));
        cx.notify();
    }

    fn records_confirmation(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let (question, _) = self.dialog_prompt.as_ref()?;
        Some(crate::components::dialog::confirm_delete_dialog(
            "settings-records-confirmation",
            true,
            *question,
            "",
            ui_text!("common.delete"),
            false,
            &self.palette,
            self.scheme,
            cx.listener(|this, _, _, cx| {
                this.dialog_prompt = None;
                cx.notify();
            }),
            cx.listener(|this, _, _, cx| {
                if let Some((_, run)) = this.dialog_prompt.take() {
                    run(this, cx);
                }
                cx.notify();
            }),
        ))
    }

    fn begin_form(
        &mut self,
        glossary_id: Option<String>,
        fields: Vec<(&'static str, String, bool)>,
        _select: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fields: Vec<_> = fields
            .into_iter()
            .map(|(label, value, masked)| {
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(label)
                        .default_value(value)
                        .masked(masked)
                })
            })
            .collect();
        if let Some(field) = fields.first() {
            field.focus_handle(cx).focus(window, cx);
        }
        self.form = Some(Form {
            glossary_id,
            fields,
        });
        self.dialog_prompt = None;
        self.scroll = ScrollHandle::new();
        cx.notify();
    }

    fn field(&self, position: usize, label: &'static str) -> Div {
        let p = self.palette;
        let mut shell = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().text_size(px(12.)).child(label));
        if let Some(input) = self
            .form
            .as_ref()
            .and_then(|form| form.fields.get(position))
        {
            shell = shell.child(
                div()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(p.input.rgb()))
                    .bg(rgb(p.content.rgb()))
                    .px(px(10.))
                    .py(px(7.))
                    .child(Input::new(input)),
            );
        }
        shell
    }

    fn settings_page(
        &mut self,
        settings: &SettingsFile,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.style_editor.is_some() {
            return self.style_editor_subpage(_window, cx);
        }
        if let Some(form) = &self.form {
            let title = if form.glossary_id.is_some() {
                ui_text!("settings.navigation.settings_page.term_edit")
            } else {
                ui_text!("settings.navigation.add_term")
            };
            let body = self.glossary_form(cx);
            let p = self.palette;
            let header = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(parts::back_button(
                    "settings-form-back",
                    false,
                    &p,
                    cx.listener(|this, _, window, cx| this.back(window, cx)),
                ))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title));
            return parts::settings_subpage(
                "settings-record-editor",
                header.into_any_element(),
                &self.scroll,
                vec![body],
                None,
            );
        }
        match self.active {
            SettingsSection::General => self.general(settings, cx),
            SettingsSection::Snapshot => self.snapshot_page(settings, cx),
            SettingsSection::Speech => self.speech_page(settings, _window, cx),
            SettingsSection::Appearance => self.appearance_page(settings, _window, cx),
            SettingsSection::Providers => self.providers_page(settings, _window, cx),
            SettingsSection::Models => self.models_page(_window, cx),
            SettingsSection::Styles => self.styles_page(settings, cx),
            SettingsSection::Glossary => self.glossary_page(cx),
            SettingsSection::Shortcuts => self.shortcuts(settings, cx),
            SettingsSection::About => self.about_page(cx),
        }
    }
}

fn flag(settings: &SettingsFile, key: &str) -> bool {
    settings
        .extra
        .get(key)
        .and_then(Value::as_bool)
        .unwrap_or_default()
}

fn text<'a>(settings: &'a SettingsFile, key: &str) -> Option<&'a str> {
    settings.extra.get(key).and_then(Value::as_str)
}

fn records(settings: &SettingsFile, key: &str) -> Vec<Value> {
    settings
        .extra
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    let mib = bytes as f64 / (1024. * 1024.);
    if mib >= 1. {
        format!("{mib:.1} MB")
    } else {
        format!("{:.0} KB", bytes as f64 / 1024.)
    }
}

fn action(id: impl Into<ElementId>, label: impl Into<SharedString>, p: ThemePalette) -> Button {
    mumo_button(id, ButtonVariant::Ghost, ButtonSize::Sm, &p).child(label.into())
}

fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>, p: ThemePalette) -> Button {
    mumo_button(id, ButtonVariant::Default, ButtonSize::Sm, &p).child(label.into())
}

fn setting_row(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    p: ThemePalette,
) -> Div {
    let description = description.into();
    div()
        .flex()
        .items_center()
        .justify_between()
        .min_h(px(52.))
        .gap(px(12.))
        .px(px(16.))
        .py(px(10.))
        .rounded(px(14.))
        .border_1()
        .border_color(parts::surface_border(&p))
        .bg(rgba_alpha(p.card, 0.72))
        .child(parts::row_copy(
            title,
            (!description.is_empty()).then_some(description.as_str()),
            &p,
        ))
}
