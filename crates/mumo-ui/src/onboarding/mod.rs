mod appearance;
mod art;
mod catalog;
mod draft;
mod language;
mod models;
mod providers;
mod ready;
mod welcome;

use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, ScrollHandle,
    StatefulInteractiveElement, Styled, Window,
    base::{FocusTrapElement, Scrollbar},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    paths::AppPaths,
    snapshot::Snapshot,
    storage::{SettingsFile, SettingsStore},
    theme::{ColorScheme, ThemePalette},
};
use serde_json::Value;

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, ListPopoverList, SmoothScrollExt, ToastMessage, ToastTone,
        local_models::{LocalModelsState, LocalPage},
        mumo_button, mumo_toast,
    },
    motion::{EASE_SETTLE, Transition, entrance, rgba_alpha},
    settings::{
        SettingsChange,
        parts::{provider_logo, surface_border},
    },
};

use art::{OnboardingArt, render_art, render_art_in_slot};
use providers::OnboardingProviderEditor;

const STEP_FADE_DURATION: Duration = Duration::from_millis(260);
const DOT_DURATION: Duration = Duration::from_millis(250);
const FLOW_WIDTH: f32 = 492.;

struct StageLayout {
    inset: f32,
    art_height: f32,
    list_height: f32,
}

impl StageLayout {
    fn for_window(window: &Window) -> Self {
        Self::below_caption(f32::from(
            crate::window::titlebar::overlay_bounds(window).size.height,
        ))
    }

    fn below_caption(height: f32) -> Self {
        // Use one stage for every step, capped to avoid sending the footer off on its own.
        const HEADING: f32 =
            12. + TextRole::StepHeading.line_height() + 7. + TextRole::UiBody.line_height() + 18.;
        const ACTIONS: f32 = 20. + crate::components::button::DEFAULT_BUTTON_HEIGHT + 18. + 21.;
        const MAX_STAGE: f32 = 156. + HEADING + 322. + ACTIONS;
        let inset = ((height - MAX_STAGE) / 2.).max(7.);
        let art_height = (136. + (height - 604.) * 0.5).clamp(86., 156.);
        let available = height - 2. * inset - art_height - HEADING - ACTIONS;
        // A partially visible next row would paint its divider over the card corners.
        let full_rows = ((available - 2.) / 64.).floor();
        let list_height = (full_rows * 64. + 2.).clamp(112., 322.);
        Self {
            inset,
            art_height,
            list_height,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Welcome = 0,
    Language = 1,
    Appearance = 2,
    Providers = 3,
    Models = 4,
    Snapshot = 5,
    Ready = 6,
}

impl Step {
    const ALL: [Self; 7] = [
        Self::Welcome,
        Self::Language,
        Self::Appearance,
        Self::Providers,
        Self::Models,
        Self::Snapshot,
        Self::Ready,
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::Ready)
    }

    fn title(self) -> &'static str {
        match self {
            Self::Welcome => ui_text!("onboarding.step.welcome"),
            Self::Language => ui_text!("onboarding.step.language"),
            Self::Appearance => ui_text!("onboarding.step.appearance"),
            Self::Providers => ui_text!("onboarding.step.providers"),
            Self::Models => ui_text!("onboarding.step.models"),
            Self::Snapshot => ui_text!("onboarding.step.snapshot"),
            Self::Ready => ui_text!("onboarding.step.ready"),
        }
    }
}

pub enum OnboardingEvent {
    Changed(SettingsChange),
    ThemePreview,
    Completed,
}

pub(super) fn initial_step(paths: &AppPaths, store: &SettingsStore) -> Option<Step> {
    if std::env::var("MUMO_DEBUG_ONBOARDING")
        .ok()
        .is_some_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            )
        })
    {
        return Some(Step::Welcome);
    }
    let settings = store.snapshot();
    let providers = mumo_core::storage::ProviderStore::new(paths);
    let saved = crate::turn_config::merged_provider_ids(&providers, &settings);
    let configured = saved
        .iter()
        .filter_map(|id| providers.load(id).ok())
        .any(|file| {
            file.enabled && mumo_core::byok::types::ProviderTransport::from_file(&file).is_some()
        });
    let local = mumo_core::byok::managed_local::local_models_list(paths).unwrap_or_default();
    let has_connection = configured || !local.is_empty();
    let pin =
        crate::turn_config::roles::role_pin(&settings, crate::turn_config::roles::Role::Translate)
            .or_else(|| settings.extra.get("model").and_then(Value::as_str));
    let has_translation = has_connection
        && pin.is_some_and(|pin| {
            crate::turn_config::load_models(paths, &settings)
                .iter()
                .any(|model| model.reference == pin)
        });
    let existing = !saved.is_empty()
        || pin.is_some()
        || settings
            .extra
            .get("onboardingCompleted")
            .and_then(Value::as_bool)
            == Some(true);
    validate_start(existing, has_connection, has_translation)
}

fn validate_start(existing: bool, has_connection: bool, has_translation: bool) -> Option<Step> {
    match (has_connection, has_translation, existing) {
        (true, true, _) => None,
        (true, false, _) => Some(Step::Models),
        (false, _, true) => Some(Step::Providers),
        (false, _, false) => Some(Step::Welcome),
    }
}

#[derive(Default)]
struct ScreenToast {
    message: Option<ToastMessage>,
    seq: u64,
    screen: usize,
}

impl ScreenToast {
    fn show(&mut self, tone: ToastTone, text: impl Into<String>) {
        self.seq = self.seq.wrapping_add(1);
        self.message = Some(ToastMessage {
            id: self.seq,
            tone,
            text: text.into(),
            title: None,
        });
    }

    fn change_screen(&mut self) {
        self.message = None;
        // Remount the toast so its exit animation cannot follow the user to the next screen.
        self.screen = self.screen.wrapping_add(1);
    }
}

pub struct OnboardingView {
    pub(super) paths: AppPaths,
    pub(super) store: Arc<SettingsStore>,
    draft: SettingsFile,
    pub(super) runtime: tokio::runtime::Handle,
    pub(super) snapshot: Option<Snapshot>,
    pub(super) palette: ThemePalette,
    pub(super) scheme: ColorScheme,
    step: Step,
    step_started_at: Option<Instant>,
    max_visited: usize,
    pub(super) welcome_started_at: Option<Instant>,
    dot_widths: [Transition<1>; Step::ALL.len()],
    provider_scroll: ScrollHandle,
    selected_preset: Option<&'static str>,
    pending_provider: Option<providers::PendingProvider>,
    suspended_provider_editors: std::collections::HashMap<String, OnboardingProviderEditor>,
    local_plan: models::LocalPlan,
    return_to_review: bool,
    editor: Option<OnboardingProviderEditor>,
    catalog: Option<catalog::Catalog>,
    catalog_request: u64,
    refreshing_empty_models: bool,
    assign_roles_after_catalog: bool,
    local_setup: Option<LocalModelsState>,
    dialog_focus: FocusHandle,
    dialog_open: bool,
    pub(super) chatgpt_welcome: bool,
    cleared_roles: std::collections::HashSet<crate::turn_config::roles::Role>,
    model_pickers: [Entity<ListPopoverList>; 4],
    setup: ready::SetupState,
    toast: ScreenToast,
    validation: crate::components::validation::Validation,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl EventEmitter<OnboardingEvent> for OnboardingView {}

impl Focusable for OnboardingView {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl OnboardingView {
    pub(super) fn new(
        paths: AppPaths,
        store: Arc<SettingsStore>,
        runtime: tokio::runtime::Handle,
        snapshot: Option<Snapshot>,
        (step, palette, scheme): (Step, ThemePalette, ColorScheme),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let model_pickers = Self::init_model_pickers(window, cx);
        let focus = cx.focus_handle();
        let draft = store.snapshot();
        let mut view = Self {
            paths,
            store,
            draft,
            runtime,
            snapshot,
            palette,
            scheme,
            step,
            step_started_at: None,
            max_visited: step.index(),
            welcome_started_at: None,
            dot_widths: std::array::from_fn(|i| {
                Transition::new([if step.index() == i { 24. } else { 7. }])
            }),
            provider_scroll: ScrollHandle::new(),
            selected_preset: None,
            pending_provider: None,
            suspended_provider_editors: Default::default(),
            local_plan: Default::default(),
            return_to_review: false,
            editor: None,
            catalog: None,
            catalog_request: 0,
            refreshing_empty_models: false,
            assign_roles_after_catalog: false,
            local_setup: None,
            dialog_focus: cx.focus_handle(),
            dialog_open: false,
            chatgpt_welcome: false,
            cleared_roles: Default::default(),
            model_pickers,
            setup: Default::default(),
            toast: ScreenToast::default(),
            validation: Default::default(),
            scroll: ScrollHandle::new(),
            focus,
        };
        view.refresh_catalog(None, false, cx);
        view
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

    /// Starts the Welcome step intro choreography once the window is actually visible.
    pub fn start_welcome_intro(&mut self, cx: &mut Context<Self>) {
        self.welcome_started_at.get_or_insert_with(Instant::now);
        cx.notify();
    }

    pub(super) fn theme_preview_palette(
        &self,
        appearance: gpui_kit::WindowAppearance,
    ) -> (ColorScheme, ThemePalette) {
        let scheme = crate::workspace::color_scheme(&self.draft, appearance);
        (
            scheme,
            crate::workspace::resolve_palette(&self.draft, scheme),
        )
    }

    pub(super) fn patch_settings(
        &mut self,
        change: SettingsChange,
        edit: impl FnOnce(&mut SettingsFile),
        cx: &mut Context<Self>,
    ) -> bool {
        edit(&mut self.draft);
        if change == SettingsChange::Theme {
            cx.emit(OnboardingEvent::ThemePreview);
        }
        cx.notify();
        true
    }

    pub(super) fn show_status(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.validation = Default::default();
        self.toast.show(ToastTone::Success, text);
        cx.notify();
    }

    pub(super) fn show_error(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.validation = Default::default();
        self.toast.show(ToastTone::Error, text);
        cx.notify();
    }

    fn back_from_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_none() || self.is_any_busy() {
            return;
        }
        self.validation = Default::default();
        self.suspend_provider_editor();
        self.toast.change_screen();
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn go_to_step(&mut self, next: Step, window: &mut Window, cx: &mut Context<Self>) {
        // A refreshed catalog can invalidate the translation pin during review edits.
        let next = if next == Step::Ready && !self.final_complete() && !self.translation_selected()
        {
            Step::Models
        } else {
            next
        };
        if next == self.step || self.is_any_busy() {
            return;
        }
        if self.step == Step::Ready {
            if !self.final_back_allowed() {
                return;
            }
            self.return_to_review = true;
        }
        if next == Step::Ready {
            self.return_to_review = false;
        }
        let now = Instant::now();
        self.step = next;
        self.toast.change_screen();
        if next == Step::Providers
            && self.max_visited >= Step::Providers.index()
            && self.catalog.is_some()
        {
            self.refresh_catalog(None, false, cx);
        }
        self.max_visited = self.max_visited.max(next.index());
        // Restart only the step transition, preserving the welcome intro on Back.
        self.step_started_at = Some(now);
        self.validation = Default::default();
        self.suspend_provider_editor();
        self.scroll.set_offset(gpui_kit::point(px(0.), px(0.)));

        if next == Step::Models {
            if self.catalog.is_some() {
                self.ensure_default_role_models(cx);
            } else {
                self.assign_roles_after_catalog = true;
            }
        }

        let duration = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            DOT_DURATION
        };
        for (i, dot) in self.dot_widths.iter_mut().enumerate() {
            let target = if i == next.index() { 24.0 } else { 7.0 };
            dot.retarget([target], now, duration, EASE_SETTLE);
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_any_busy() || self.dialog_open {
            return;
        }
        match self.step {
            Step::Providers if let Some(editor) = &self.editor => {
                if !editor.is_chatgpt_oauth()
                    || (editor.oauth_status.connected && !editor.oauth_status.needs_reauth)
                {
                    self.save_provider_and_advance(window, cx);
                }
            }
            Step::Providers if self.local_setup.is_some() => {
                if self.translation_selected() {
                    self.go_to_step(Step::Models, window, cx);
                }
            }
            Step::Providers if self.selected_preset.is_some() => {
                self.open_selected_provider(window, cx);
            }
            Step::Providers => {}
            Step::Models if self.models_empty() => {
                if self.can_retry_empty_models() {
                    self.retry_empty_models(cx);
                }
            }
            Step::Models if !self.translation_selected() => {}
            Step::Ready => self.final_primary(window, cx),
            Step::Language | Step::Appearance | Step::Models
                if self.return_to_review && self.translation_selected() =>
            {
                self.go_to_step(Step::Ready, window, cx);
            }
            step => self.go_to_step(Step::from_index(step.index() + 1), window, cx),
        }
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_any_busy() {
            return;
        }
        if self.step == Step::Providers && self.editor.is_some() {
            self.back_from_editor(window, cx);
        } else if self.step == Step::Providers && self.local_setup.is_some() {
            self.back_from_local_setup(window, cx);
        } else {
            self.go_to_step(
                Step::from_index(self.step.index().saturating_sub(1)),
                window,
                cx,
            );
        }
    }

    fn catalog_loading(&self) -> AnyElement {
        crate::settings::parts::group_surface(&self.palette)
            .child(crate::settings::parts::empty_note(
                ui_text!("onboarding.models.loading"),
                &self.palette,
            ))
            .into_any_element()
    }

    fn is_any_busy(&self) -> bool {
        self.editor
            .as_ref()
            .is_some_and(OnboardingProviderEditor::is_busy)
            || self
                .local_setup
                .as_ref()
                .is_some_and(LocalModelsState::is_busy)
            || self.refreshing_empty_models
            || self.final_busy()
    }

    fn render_header(
        &self,
        models_empty: bool,
        layout: &StageLayout,
        field_toast: Option<crate::components::MumoToast>,
    ) -> Option<AnyElement> {
        let p = self.palette;
        // Connection details use a smaller, shared badge so there is room for their form.
        let details =
            self.step == Step::Providers && (self.editor.is_some() || self.local_setup.is_some());
        let slot = if details {
            layout.art_height.min(100.)
        } else {
            layout.art_height
        };
        let illustration = |art| render_art_in_slot(art, slot);
        let badge = |logo: AnyElement| {
            div()
                .size(px(66.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(rgb(p.secondary.rgb()))
                .child(logo)
        };
        let (image, title, description): (_, gpui_kit::SharedString, _) = match self.step {
            Step::Ready if self.final_back_allowed() => (
                illustration(OnboardingArt::Confirm),
                ui_text!("onboarding_final.review").into(),
                Some(ui_text!("onboarding_final.edit_hint")),
            ),
            Step::Welcome | Step::Ready => return None,
            Step::Providers if let Some(ed) = &self.editor => {
                let logo = if ed.is_chatgpt_oauth()
                    && (ed.oauth_status.needs_reauth || ed.models_fetch_failed)
                {
                    div()
                        .w(px(36.))
                        .child(render_art(OnboardingArt::AuthFailure))
                        .into_any_element()
                } else {
                    provider_logo(&ed.preset_id, ed.kind, 34., &p)
                };
                (
                    badge(logo),
                    ui_fmt!(
                        "onboarding.providers.connect_heading",
                        name = ed.preset_name
                    )
                    .into(),
                    ed.is_chatgpt_oauth()
                        .then(|| ui_text!("onboarding.providers.oauth_description")),
                )
            }
            Step::Providers if let Some(local) = &self.local_setup => (
                badge(icon(I::Desktop, 34.).into_any_element()),
                local
                    .page
                    .title(ui_text!("onboarding.providers.local_heading"))
                    .into(),
                (local.page == LocalPage::Library)
                    .then(|| ui_text!("onboarding.providers.local_description")),
            ),
            Step::Language => (
                illustration(OnboardingArt::Language),
                self.step.title().into(),
                Some(ui_text!("onboarding.language.description")),
            ),
            Step::Appearance => (
                illustration(OnboardingArt::Appearance),
                self.step.title().into(),
                Some(ui_text!("onboarding.appearance.description")),
            ),
            Step::Providers => (
                illustration(OnboardingArt::Provider),
                self.step.title().into(),
                Some(ui_text!("onboarding.providers.description")),
            ),
            Step::Snapshot => (
                illustration(OnboardingArt::Snapshot),
                self.step.title().into(),
                Some(ui_text!("onboarding.snapshot.description")),
            ),
            Step::Models if models_empty => (
                render_art(OnboardingArt::EmptyModels),
                ui_text!("onboarding.models.empty_heading").into(),
                Some(if self.can_retry_empty_models() {
                    ui_text!("onboarding.models.empty_subtitle")
                } else {
                    ui_text!("onboarding.models.empty_back_subtitle")
                }),
            ),
            Step::Models => (
                illustration(OnboardingArt::Models),
                self.step.title().into(),
                Some(ui_text!("onboarding.models.description")),
            ),
        };
        // Reuse the decorative slot so an error never reduces the form viewport.
        let has_error = field_toast.is_some();
        let visual = field_toast.map_or(image.into_any_element(), IntoElement::into_any_element);
        Some(
            div()
                .flex()
                .flex_col()
                .items_center()
                .w_full()
                .when(!models_empty, |header| header.pb(px(18.)))
                .child(
                    div()
                        .flex()
                        .w_full()
                        .when_else(
                            has_error,
                            |row| row.min_h(px(slot)),
                            |row| row.h(px(if models_empty { 36. } else { slot })),
                        )
                        .items_center()
                        .justify_center()
                        .mb(px(12.))
                        .child(visual),
                )
                .child(
                    div()
                        .text_role(TextRole::StepHeading)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_center()
                        .child(title),
                )
                .when_some(description, |header, description| {
                    header.child(
                        div()
                            .mt(px(7.))
                            .text_role(TextRole::UiBody)
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .text_center()
                            .child(description),
                    )
                })
                .into_any_element(),
        )
    }

    fn render_stepper(&self, now: Instant, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let idx = self.step.index();
        let reduce_motion = cx.reduce_motion();
        let duration = if reduce_motion {
            Duration::ZERO
        } else {
            DOT_DURATION
        };

        let mut any_dot_anim = false;
        let mut dots = div()
            .flex()
            .items_center()
            .gap(px(1.))
            .px(px(7.))
            .rounded_full()
            .bg(rgba_alpha(p.muted, 0.55))
            .border_1()
            .border_color(surface_border(&p));

        let can_jump_back = self.editor.is_none()
            && !(self.step == Step::Providers && self.local_setup.is_some())
            && !self.is_any_busy()
            && self.step != Step::Ready;
        for (i, step) in Step::ALL.into_iter().enumerate() {
            let ([width], moving) = self.dot_widths[i].sample(now, duration, EASE_SETTLE);
            if moving {
                any_dot_anim = true;
            }
            let active = i == idx;
            let done = i < idx;
            let dot_bg: gpui_kit::Hsla = if active {
                rgb(p.primary.rgb()).into()
            } else if done {
                rgba_alpha(p.primary, 0.60)
            } else {
                rgba_alpha(p.muted_foreground, 0.35)
            };
            // Keep the seven-pixel mark while extending its target into the surrounding space.
            let dot = div().w(px(width)).h(px(7.)).rounded_full().bg(dot_bg);
            let target_width = px(width + 6.);
            if done && can_jump_back {
                dots = dots.child(
                    mumo_button(
                        ("ob-step-dot", i),
                        ButtonVariant::Ghost,
                        ButtonSize::IconXs,
                        &p,
                    )
                    .w(target_width)
                    .h(px(19.))
                    .accessibility_label(step.title())
                    .focus_visible(move |button| button.bg(rgba_alpha(p.ring, 0.18)))
                    .child(dot)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go_to_step(step, window, cx);
                    })),
                );
            } else {
                dots = dots.child(div().w(target_width).px(px(3.)).py(px(6.)).child(dot));
            }
        }
        if any_dot_anim {
            window.request_animation_frame();
        }
        dots.into_any_element()
    }

    fn render_footer(
        &self,
        now: Instant,
        models_empty: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let (label, blocked) = if models_empty {
            (
                ui_text!("onboarding.models.empty_retry"),
                self.is_any_busy(),
            )
        } else if self.step == Step::Ready {
            (self.final_primary_label(), self.is_any_busy())
        } else if let Some(ed) = &self.editor {
            (
                if ed.can_retry_fetch() {
                    ui_text!("onboarding.footer.retry_fetch")
                } else {
                    ui_text!("onboarding.footer.next")
                },
                ed.is_busy()
                    || (ed.is_chatgpt_oauth()
                        && (!ed.oauth_status.connected || ed.oauth_status.needs_reauth)),
            )
        } else {
            (
                ui_text!("onboarding.footer.next"),
                self.is_any_busy()
                    || match self.step {
                        Step::Providers if self.local_setup.is_some() => {
                            !self.translation_selected()
                        }
                        Step::Providers => self.selected_preset.is_none(),
                        Step::Models => !self.translation_selected(),
                        _ => false,
                    },
            )
        };
        let show_steps = self.step != Step::Ready || self.final_back_allowed();
        let mut footer = div()
            .flex_shrink_0()
            .w_full()
            .max_w(px(FLOW_WIDTH))
            .mx_auto()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(18.));
        if label.is_empty() {
            return footer.into_any_element();
        }
        let complete = self.step == Step::Ready && self.final_complete();
        let show_next = !models_empty || self.can_retry_empty_models();
        let back = if show_steps {
            mumo_button("ob-prev", ButtonVariant::Secondary, ButtonSize::Default, &p)
                .min_w(px(90.))
                .disabled(self.is_any_busy())
                .text_label(if models_empty {
                    ui_text!("onboarding.models.empty_back")
                } else {
                    ui_text!("onboarding.footer.back")
                })
                .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)))
                .into_any_element()
        } else {
            self.final_secondary(cx)
        };
        let next = mumo_button("ob-next", ButtonVariant::Default, ButtonSize::Default, &p)
            .min_w(px(132.))
            .disabled(blocked)
            .text_label(label)
            .on_click(cx.listener(|this, _, window, cx| this.advance(window, cx)));
        footer = footer
            .pt(px(if show_steps && !models_empty {
                20.
            } else {
                28.
            }))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .when_else(
                        complete || !show_next,
                        |row| row.justify_center(),
                        |row| row.justify_between(),
                    )
                    .gap(px(14.))
                    .when(!complete, |row| row.child(back))
                    .when(show_next, |row| row.child(next)),
            );
        footer
            .when(show_steps && !models_empty, |footer| {
                footer.child(self.render_stepper(now, window, cx))
            })
            .into_any_element()
    }
}

impl Render for OnboardingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let now = Instant::now();

        let opacity = entrance(
            self.step_started_at,
            now,
            Duration::ZERO,
            STEP_FADE_DURATION,
            EASE_SETTLE,
            window,
            cx,
        );
        let layout = StageLayout::for_window(window);
        let models_empty = self.step == Step::Models && self.models_empty();
        let step_body = match self.step {
            Step::Welcome => self.render_welcome(now, window, cx),
            Step::Language => self.render_language(cx),
            Step::Appearance => self.render_appearance(cx),
            Step::Providers => self.render_providers(window, cx),
            Step::Models => self.render_models(window, cx),
            Step::Snapshot => self.render_snapshot_step(cx),
            Step::Ready => self.render_final_step(window, cx),
        };
        let footer =
            (self.step != Step::Welcome).then(|| self.render_footer(now, models_empty, window, cx));
        let local_dialog = self
            .local_setup
            .as_ref()
            .filter(|_| matches!(self.step, Step::Providers | Step::Models))
            .and_then(|state| state.download_dialog(&self.paths, &p, self.scheme, cx));
        let dialog = self.chatgpt_welcome_dialog(cx).or(local_dialog);
        if self.dialog_open != dialog.is_some() {
            self.dialog_open = dialog.is_some();
            let target = if self.dialog_open {
                self.dialog_focus.clone()
            } else {
                self.focus.clone()
            };
            window.defer(cx, move |window, cx| target.focus(window, cx));
        }
        let dialog = dialog.map(|dialog| {
            div()
                .id("onboarding-dialog")
                .absolute()
                .inset_0()
                .track_focus(&self.dialog_focus)
                .child(dialog)
                .focus_trap("onboarding-dialog-focus", &self.dialog_focus)
        });
        let field_error = self.validation.is_active() && self.toast.message.is_some();
        let toast_id = if field_error {
            "onboarding-field-toast"
        } else {
            "onboarding-toast"
        };
        let toast = mumo_toast(
            (toast_id, self.toast.screen),
            self.toast.message.clone(),
            &p,
        )
        .on_dismiss(cx.listener(|this, _, _, cx| {
            this.toast.message = None;
            cx.notify();
        }));
        // Bind the toast to the content area so even its exit animation clears the actions.
        // The empty catalog has no body; its retry error needs the uncollapsed overlay.
        let (field_toast, body_toast, overlay_toast) = if dialog.is_some() || models_empty {
            (None, None, Some(toast))
        } else if field_error {
            (Some(toast.in_flow()), None, None)
        } else {
            (
                None,
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .overflow_hidden()
                        .child(toast.bottom_offset(2.)),
                ),
                None,
            )
        };
        let header = self.render_header(models_empty, &layout, field_toast);
        let anchored = header.is_some() && !models_empty;
        let gutter = if window.viewport_size().width <= px(470.) {
            px(12.)
        } else {
            px(16.)
        };

        div()
            .id("onboarding-root")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(rgb(p.background.rgb()))
            .text_color(rgb(p.foreground.rgb()))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                if this.chatgpt_welcome {
                    if matches!(key, "escape" | "enter") {
                        this.chatgpt_welcome = false;
                        this.focus.focus(window, cx);
                        cx.notify();
                    }
                    cx.stop_propagation();
                    return;
                }
                if key == "escape" {
                    if this.dialog_open {
                        this.close_local_variant(cx);
                        cx.stop_propagation();
                    } else if this.step == Step::Providers
                        && (this.editor.is_some() || this.local_setup.is_some())
                    {
                        this.back(window, cx);
                        cx.stop_propagation();
                    }
                } else if key == "enter" && this.focus.is_focused(window) && !this.dialog_open {
                    if this.step != Step::Welcome
                        || cx.reduce_motion()
                        || this
                            .welcome_started_at
                            .is_some_and(|start| start.elapsed() >= Duration::from_millis(2440))
                    {
                        this.advance(window, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .justify_center()
            .py(px(if anchored { layout.inset } else { 10. }))
            .when_some(header, |stage, header| {
                stage.child(
                    div()
                        .flex_shrink_0()
                        .px(gutter)
                        .opacity(opacity)
                        .child(div().w_full().max_w(px(FLOW_WIDTH)).mx_auto().child(header)),
                )
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .when_else(anchored, |body| body.flex_1(), |body| body.flex_initial())
                    .min_h_0()
                    .child(
                        div()
                            .id("onboarding-scroll")
                            .w_full()
                            .min_h_0()
                            .overflow_y_scroll()
                            .smooth_scroll(&self.scroll)
                            .px(gutter)
                            .child(
                                div()
                                    .opacity(opacity)
                                    .w_full()
                                    .max_w(px(FLOW_WIDTH))
                                    .mx_auto()
                                    .child(step_body),
                            ),
                    )
                    .child(Scrollbar::vertical(&self.scroll))
                    .children(body_toast),
            )
            .when_some(footer, |stage, footer| {
                stage.child(div().flex_shrink_0().px(gutter).child(footer))
            })
            .children(dialog)
            .children(overlay_toast)
    }
}

#[cfg(test)]
mod tests;
