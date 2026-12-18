mod items;
mod navigation;
mod pages;
pub(crate) use pages::models::RoleUi;
mod panel;
pub(crate) mod parts;
mod search;
mod section;

use crate::components::button::ButtonLabelExt as _;
use crate::components::input::InputLabelExt as _;
use crate::components::local_models;
use crate::typography::{TextRole, TextRoleExt};
pub(crate) use pages::appearance::theme_palette;
pub(crate) use pages::snapshot::snapshot_download_details;
use pages::{about, appearance, providers, snapshot, speech};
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
    BackgroundImage,
    Providers,
    Models,
    Speech,
    Snapshot,
    Glossary,
    Styles,
}

pub enum SettingsEvent {
    UpdateNotice(Option<String>),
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
    ime_escape: bool,
    ime_keys: Option<Subscription>,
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
    validation: crate::components::validation::Validation,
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
            ime_escape: false,
            ime_keys: None,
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
            validation: Default::default(),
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
                cx.background_executor().timer(Duration::from_secs(5)).await;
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
        cx.subscribe(&controller, |this, source, event, cx| {
            use crate::speech_controller::SpeechEvent;
            if this.speech.as_ref() != Some(&source) {
                return;
            }
            match event {
                SpeechEvent::CatalogUpdated { id, prefetch } => {
                    this.speech_catalog_updated(id, *prefetch, cx);
                }
                SpeechEvent::SystemVoicesUpdated { error }
                    if this.opened && this.active == SettingsSection::Speech =>
                {
                    if let Some(err) = error {
                        this.error(err.clone(), cx);
                    }
                    cx.notify();
                }
                _ => {}
            }
        })
        .detach();
        self.speech = Some(controller);
        cx.notify();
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
                    gpui_kit::base::input::InputAccessibility::new(Some(gpui_kit::Role::TextInput))
                        .with_label(Some(label.into())),
                );
            });
        }
        if let Some(input) = &self.glossary_search {
            input.update(cx, |state, cx| {
                state.set_placeholder(ui_text!("settings.glossary.filter_placeholder"), window, cx);
            });
        }
        if let Some(appearance) = &self.appearance {
            let label = ui_text!("settings.appearance.category.search");
            appearance.theme_filter.update(cx, |state, cx| {
                state.set_placeholder(label, window, cx);
                state.set_accessibility(
                    gpui_kit::base::input::InputAccessibility::new(Some(gpui_kit::Role::TextInput))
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
                list.set_search_title(ui_text!("settings.speech.fields.engine"), window, cx);
                list.set_empty_label(ui_text!("common.no_results"));
            });
            speech.add_lang_list.update(cx, |list, cx| {
                list.set_search_title(ui_text!("settings.speech.fields.language"), window, cx);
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
                        ui_text!("settings.speech.fields.voice_id_placeholder"),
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

    fn change(
        &mut self,
        kind: SettingsChange,
        change: impl FnOnce(&mut SettingsFile),
        cx: &mut Context<Self>,
    ) -> bool {
        if let Err(error) = self.store.patch(change) {
            self.error(
                ui_fmt!("settings.navigation.settings_save_error", error = error),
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

    fn field_error(
        &mut self,
        field: Entity<InputState>,
        scroll: ScrollHandle,
        text: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error(text, cx);
        self.validation
            .mark(&field, &scroll, window, cx, Self::clear_field_error);
    }

    fn clear_field_error(&mut self) {
        if self.validation.is_active() {
            self.validation = Default::default();
            self.toast = None;
        }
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
        self.validation = Default::default();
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
                        .input_label(label)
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
            .child(div().text_role(TextRole::Label).child(label));
        if let Some(input) = self
            .form
            .as_ref()
            .and_then(|form| form.fields.get(position))
        {
            shell = shell.child(
                self.validation.decorate(
                    div()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(p.input.rgb()))
                        .bg(rgb(p.content.rgb()))
                        .px(px(10.))
                        .py(px(7.))
                        .child(Input::new(input)),
                    input,
                    &p,
                ),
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
                ui_text!("settings.navigation.edit_term")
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
                Some(self.field_toast(cx)),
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

pub(crate) fn empty_headline_animation_enabled(settings: &SettingsFile) -> bool {
    settings
        .extra
        .get("emptyHeadlineAnimation")
        .and_then(Value::as_bool)
        .unwrap_or(true)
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
    mumo_button(id, ButtonVariant::Ghost, ButtonSize::Sm, &p).text_label(label)
}

fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>, p: ThemePalette) -> Button {
    mumo_button(id, ButtonVariant::Default, ButtonSize::Sm, &p).text_label(label)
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
