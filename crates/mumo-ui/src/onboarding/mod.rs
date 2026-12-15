mod appearance;
mod catalog;
mod models;
mod providers;
mod ready;
mod welcome;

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
    snapshot::{Snapshot, models::OcrStatus},
    storage::{ProviderStore, SettingsFile, SettingsStore},
    theme::{ColorScheme, ThemePalette},
};
use serde_json::{Value, json};

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        AvatarMood, AvatarVariant, ButtonSize, ButtonVariant, ListPopoverList, SmoothScrollExt,
        ToastMessage, ToastTone, assistant_avatar, local_models::LocalModelsState, mumo_button,
        mumo_icon_button, mumo_toast,
    },
    motion::{EASE_SETTLE, Transition, entrance, mix, rgba_alpha},
    settings::{
        SettingsChange,
        parts::{logo_tile, surface_border},
    },
};

use providers::OnboardingProviderEditor;
use ready::SnapshotDownloadDialog;

const STEP_SLIDE_DURATION: Duration = Duration::from_millis(230);
const DOT_DURATION: Duration = Duration::from_millis(250);
const FOOTER_HEIGHT: f32 = 58.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Welcome = 0,
    Appearance = 1,
    Providers = 2,
    Models = 3,
    Ready = 4,
}

impl Step {
    const ALL: [Self; 5] = [
        Self::Welcome,
        Self::Appearance,
        Self::Providers,
        Self::Models,
        Self::Ready,
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn from_index(i: usize) -> Self {
        match i {
            0 => Self::Welcome,
            1 => Self::Appearance,
            2 => Self::Providers,
            3 => Self::Models,
            _ => Self::Ready,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Welcome => ui_text!("onboarding.step.welcome"),
            Self::Appearance => ui_text!("onboarding.step.appearance"),
            Self::Providers => ui_text!("onboarding.step.providers"),
            Self::Models => ui_text!("onboarding.step.models"),
            Self::Ready => ui_text!("onboarding.step.ready"),
        }
    }
}

pub enum OnboardingEvent {
    Changed(SettingsChange),
    Completed,
}

pub fn should_show_onboarding(paths: &AppPaths, store: &SettingsStore) -> bool {
    if std::env::var("MUMO_DEBUG_ONBOARDING")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
    {
        return true;
    }
    let settings = store.snapshot();
    if let Some(done) = settings
        .extra
        .get("onboardingCompleted")
        .and_then(Value::as_bool)
    {
        return !done;
    }
    // Existing users who already configured providers skip onboarding automatically.
    let has_providers = !list_providers(paths).is_empty()
        || settings
            .extra
            .get("providerIds")
            .and_then(Value::as_array)
            .is_some_and(|arr| !arr.is_empty());
    if has_providers {
        let _ = store.patch(|s| {
            s.extra.insert("onboardingCompleted".into(), json!(true));
        });
        return false;
    }
    true
}

pub(super) fn list_providers(paths: &AppPaths) -> Vec<mumo_core::storage::ProviderFile> {
    let store = ProviderStore::new(paths);
    let Ok(ids) = store.list_ids() else {
        return Vec::new();
    };
    ids.into_iter()
        .filter_map(|id| store.load(&id).ok())
        .collect()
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
    pub(super) runtime: tokio::runtime::Handle,
    pub(super) snapshot: Option<Snapshot>,
    pub(super) palette: ThemePalette,
    pub(super) scheme: ColorScheme,
    step: Step,
    step_dir: f32,
    step_started_at: Option<Instant>,
    max_visited: usize,
    pub(super) welcome_started_at: Option<Instant>,
    dot_widths: [Transition<1>; 5],
    editor: Option<OnboardingProviderEditor>,
    catalog: Option<catalog::Catalog>,
    catalog_request: u64,
    assign_roles_after_catalog: bool,
    local_setup: Option<LocalModelsState>,
    local_dialog_focus: FocusHandle,
    local_dialog_open: bool,
    pub(super) other_presets_open: bool,
    chatgpt_connected: bool,
    pub(super) chatgpt_welcome: bool,
    pub(super) models_overrides_open: bool,
    cleared_roles: std::collections::HashSet<crate::turn_config::roles::Role>,
    model_pickers: [Entity<ListPopoverList>; 4],
    ocr: Option<OcrStatus>,
    snapshot_dialog: Option<SnapshotDownloadDialog>,
    toast: ScreenToast,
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
    pub fn new(
        paths: AppPaths,
        store: Arc<SettingsStore>,
        runtime: tokio::runtime::Handle,
        snapshot: Option<Snapshot>,
        (palette, scheme): (ThemePalette, ColorScheme),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let model_pickers = Self::init_model_pickers(window, cx);
        let focus = cx.focus_handle();
        let mut view = Self {
            paths,
            store,
            runtime,
            snapshot,
            palette,
            scheme,
            step: Step::Welcome,
            step_dir: 1.0,
            step_started_at: None,
            max_visited: 0,
            welcome_started_at: None,
            dot_widths: [
                Transition::new([24.0]),
                Transition::new([7.0]),
                Transition::new([7.0]),
                Transition::new([7.0]),
                Transition::new([7.0]),
            ],
            editor: None,
            catalog: None,
            catalog_request: 0,
            assign_roles_after_catalog: false,
            local_setup: None,
            local_dialog_focus: cx.focus_handle(),
            local_dialog_open: false,
            other_presets_open: true,
            chatgpt_connected: false,
            chatgpt_welcome: false,
            models_overrides_open: false,
            cleared_roles: Default::default(),
            model_pickers,
            ocr: None,
            snapshot_dialog: None,
            toast: ScreenToast::default(),
            scroll: ScrollHandle::new(),
            focus,
        };
        view.load_ocr_status(cx);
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
        self.welcome_started_at = Some(Instant::now());
        cx.notify();
    }

    pub(super) fn patch_settings(
        &mut self,
        change: SettingsChange,
        edit: impl FnOnce(&mut SettingsFile),
        cx: &mut Context<Self>,
    ) -> bool {
        if let Err(err) = self.store.patch(edit) {
            self.show_error(
                ui_fmt!("onboarding.providers.settings_save_failed", err = err),
                cx,
            );
            return false;
        }
        if change == SettingsChange::Providers {
            self.refresh_catalog(None, false, cx);
        }
        cx.emit(OnboardingEvent::Changed(change));
        cx.notify();
        true
    }

    pub(super) fn show_status(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.toast.show(ToastTone::Success, text);
        cx.notify();
    }

    pub(super) fn show_error(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.toast.show(ToastTone::Error, text);
        cx.notify();
    }

    fn back_from_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_none() || self.is_any_busy() {
            return;
        }
        self.editor = None;
        self.toast.change_screen();
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn go_to_step(&mut self, next: Step, window: &mut Window, cx: &mut Context<Self>) {
        if next == self.step || self.is_any_busy() {
            return;
        }
        let now = Instant::now();
        self.step_dir = if next.index() >= self.step.index() {
            1.0
        } else {
            -1.0
        };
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
        self.editor = None;
        self.local_setup = None;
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

    fn finish(&mut self, cx: &mut Context<Self>) {
        if self.is_any_busy() || self.chatgpt_welcome {
            return;
        }
        if let Err(err) = self.store.patch(|s| {
            s.extra.insert("onboardingCompleted".into(), json!(true));
        }) {
            self.show_error(
                ui_fmt!("onboarding.providers.settings_save_failed", err = err),
                cx,
            );
            return;
        }
        cx.emit(OnboardingEvent::Completed);
    }

    fn has_any_configured_provider(&self) -> bool {
        self.catalog
            .as_ref()
            .is_some_and(|catalog| !catalog.models.is_empty())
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
            || self.is_snapshot_download_active()
    }

    fn render_header(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        if self.step == Step::Welcome {
            return None;
        }
        if self.step == Step::Providers
            && let Some(ed) = &self.editor
        {
            let busy = ed.is_busy();
            return Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .w_full()
                    .child(
                        mumo_icon_button(
                            "ob-ed-back",
                            I::ArrowLeft,
                            ui_text!("onboarding.footer.back"),
                            ButtonSize::Icon,
                            &p,
                        )
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.back_from_editor(window, cx);
                        })),
                    )
                    .child(logo_tile(&ed.preset_id, ed.kind, &p))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(ed.preset_name.clone()),
                    )
                    .into_any_element(),
            );
        }
        if self.step == Step::Providers
            && let Some(local) = &self.local_setup
        {
            let busy = local.is_busy();
            return Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .w_full()
                    .child(
                        mumo_icon_button(
                            "ob-local-back",
                            I::ArrowLeft,
                            ui_text!("onboarding.footer.back"),
                            ButtonSize::Icon,
                            &p,
                        )
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.back_from_local_setup(window, cx);
                        })),
                    )
                    .child(logo_tile(
                        "mumo-local",
                        mumo_core::byok::types::ProviderKind::ManagedLocal,
                        &p,
                    ))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(
                                local
                                    .page
                                    .title(ui_text!("onboarding.providers.local_title")),
                            ),
                    )
                    .into_any_element(),
            );
        }

        let is_ready = self.step == Step::Ready;
        let mood = if is_ready {
            AvatarMood::Happy
        } else {
            AvatarMood::Neutral
        };
        Some(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .child(assistant_avatar(
                    "onboarding-header-avatar",
                    AvatarVariant::Ghost,
                    mood,
                    50.,
                ))
                .child(
                    div()
                        .text_size(if is_ready { px(26.) } else { px(21.) })
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.step.title()),
                )
                .into_any_element(),
        )
    }

    fn render_footer(&self, now: Instant, window: &Window, cx: &mut Context<Self>) -> AnyElement {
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
            .gap(px(7.))
            .px(px(10.))
            .py(px(6.))
            .rounded_full()
            .bg(rgba_alpha(p.muted, 0.55))
            .border_1()
            .border_color(surface_border(&p));

        for (i, step) in Step::ALL.into_iter().enumerate() {
            let ([width], moving) = self.dot_widths[i].sample(now, duration, EASE_SETTLE);
            if moving {
                any_dot_anim = true;
            }
            let active = i == idx;
            let done = i < idx;
            let clickable = i <= self.max_visited
                && !active
                && self.editor.is_none()
                && self.local_setup.is_none();
            let dot_bg: gpui_kit::Hsla = if active {
                rgb(p.primary.rgb()).into()
            } else if done {
                rgba_alpha(p.primary, 0.60)
            } else {
                rgba_alpha(p.muted_foreground, 0.35)
            };
            dots = dots.child(
                div()
                    .id(("ob-step-dot", i))
                    .w(px(width))
                    .h(px(7.))
                    .rounded_full()
                    .bg(dot_bg)
                    .when(clickable, |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.go_to_step(step, window, cx);
                            }))
                    }),
            );
        }
        if any_dot_anim {
            window.request_animation_frame();
        }

        let left: AnyElement = if self.step == Step::Welcome {
            div().into_any_element()
        } else if let Some(ed) = &self.editor {
            mumo_button(
                "ob-bottom-ed-back",
                ButtonVariant::Ghost,
                ButtonSize::Default,
                &p,
            )
            .disabled(ed.is_busy())
            .child(icon(I::ArrowLeft, 15.))
            .child(ui_text!("onboarding.footer.back"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.back_from_editor(window, cx);
            }))
            .into_any_element()
        } else if let Some(local) = &self.local_setup {
            mumo_button(
                "ob-bottom-local-back",
                ButtonVariant::Ghost,
                ButtonSize::Default,
                &p,
            )
            .disabled(local.is_busy())
            .child(icon(I::ArrowLeft, 15.))
            .child(ui_text!("onboarding.footer.back"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.back_from_local_setup(window, cx);
            }))
            .into_any_element()
        } else {
            mumo_button("ob-prev", ButtonVariant::Ghost, ButtonSize::Default, &p)
                .child(icon(I::ArrowLeft, 15.))
                .child(ui_text!("onboarding.footer.back"))
                .on_click(cx.listener(|this, _, window, cx| {
                    let prev = Step::from_index(this.step.index().saturating_sub(1));
                    this.go_to_step(prev, window, cx);
                }))
                .into_any_element()
        };

        let right: AnyElement = if self.step == Step::Welcome {
            div().into_any_element()
        } else if let Some(ed) = &self.editor {
            let busy = ed.is_busy();
            if ed.is_chatgpt_oauth() {
                if ed.oauth_status.connected && ed.models_fetch_failed {
                    mumo_button(
                        "ob-provider-retry-oauth",
                        ButtonVariant::Default,
                        ButtonSize::Default,
                        &p,
                    )
                    .disabled(busy)
                    .child(if ed.saving {
                        ui_text!("onboarding.footer.saving")
                    } else {
                        ui_text!("onboarding.footer.retry_fetch")
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.retry_onboarding_oauth_model_fetch(window, cx);
                    }))
                    .into_any_element()
                } else if ed.oauth_status.connected {
                    mumo_button(
                        "ob-provider-oauth-next",
                        ButtonVariant::Default,
                        ButtonSize::Default,
                        &p,
                    )
                    .disabled(busy)
                    .child(ui_text!("onboarding.footer.next"))
                    .child(icon(I::ArrowRight, 14.))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.go_to_step(Step::Models, window, cx);
                    }))
                    .into_any_element()
                } else {
                    div().into_any_element()
                }
            } else {
                let primary_label = if ed.saving {
                    ui_text!("onboarding.footer.saving")
                } else if ed.can_retry_fetch() {
                    ui_text!("onboarding.footer.retry_fetch")
                } else {
                    ui_text!("onboarding.footer.next")
                };
                mumo_button(
                    "ob-provider-next",
                    ButtonVariant::Default,
                    ButtonSize::Default,
                    &p,
                )
                .disabled(busy)
                .child(primary_label)
                .when(!ed.saving && !ed.can_retry_fetch(), |b| {
                    b.child(icon(I::ArrowRight, 14.))
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.save_provider_and_advance(window, cx);
                }))
                .into_any_element()
            }
        } else if let Some(local) = &self.local_setup {
            let busy = local.is_busy();
            let has_local = !local.installed.is_empty();
            if has_local {
                mumo_button(
                    "ob-local-next",
                    ButtonVariant::Default,
                    ButtonSize::Default,
                    &p,
                )
                .disabled(busy)
                .child(ui_text!("onboarding.footer.next"))
                .child(icon(I::ArrowRight, 14.))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.go_to_step(Step::Models, window, cx);
                }))
                .into_any_element()
            } else {
                div().into_any_element()
            }
        } else {
            match self.step {
                Step::Welcome => div().into_any_element(),
                Step::Appearance | Step::Models => {
                    mumo_button("ob-next", ButtonVariant::Default, ButtonSize::Default, &p)
                        .disabled(self.step == Step::Models && self.catalog.is_none())
                        .child(ui_text!("onboarding.footer.next"))
                        .child(icon(I::ArrowRight, 14.))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let next = Step::from_index((this.step.index() + 1).min(4));
                            this.go_to_step(next, window, cx);
                        }))
                        .into_any_element()
                }
                Step::Providers => {
                    if self.has_any_configured_provider() {
                        mumo_button("ob-next", ButtonVariant::Default, ButtonSize::Default, &p)
                            .child(ui_text!("onboarding.footer.next"))
                            .child(icon(I::ArrowRight, 14.))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.go_to_step(Step::Models, window, cx);
                            }))
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    }
                }
                Step::Ready => mumo_button("ob-finish", ButtonVariant::Default, ButtonSize::Lg, &p)
                    .child(ui_text!("onboarding.footer.open_mumo"))
                    .child(icon(I::ArrowRight, 14.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.finish(cx);
                    }))
                    .into_any_element(),
            }
        };

        div()
            .flex_shrink_0()
            .h(px(FOOTER_HEIGHT))
            .px(px(24.))
            .pb(px(10.))
            .when_else(
                window.viewport_size().width < px(560.),
                |footer| footer.flex().justify_between(),
                |footer| footer.grid().grid_cols(3),
            )
            .items_center()
            .child(div().flex().flex_shrink_0().justify_start().child(left))
            .child(div().flex().flex_shrink_0().justify_center().child(dots))
            .child(div().flex().flex_shrink_0().justify_end().child(right))
            .into_any_element()
    }
}

impl Render for OnboardingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let now = Instant::now();

        let slide_t = entrance(
            self.step_started_at,
            now,
            Duration::ZERO,
            STEP_SLIDE_DURATION,
            EASE_SETTLE,
            window,
            cx,
        );
        let slide_x = mix(18.0 * self.step_dir, 0.0, slide_t);

        let header = self.render_header(cx);
        let step_body = match self.step {
            Step::Welcome => self.render_welcome(now, window, cx),
            Step::Appearance => self.render_appearance(cx),
            Step::Providers => self.render_providers(window, cx),
            Step::Models => self.render_models(window, cx),
            Step::Ready => self.render_ready(cx),
        };
        let footer = self.render_footer(now, window, cx);
        let dialog = self.render_snapshot_dialog(cx);
        let local_dialog = self
            .local_setup
            .as_ref()
            .and_then(|state| state.download_dialog(&self.paths, &p, self.scheme, cx));
        if self.local_dialog_open != local_dialog.is_some() {
            self.local_dialog_open = local_dialog.is_some();
            let target = if self.local_dialog_open {
                self.local_dialog_focus.clone()
            } else {
                self.focus.clone()
            };
            window.defer(cx, move |window, cx| target.focus(window, cx));
        }
        let local_dialog = local_dialog.map(|dialog| {
            div()
                .id("onboarding-local-dialog")
                .absolute()
                .inset_0()
                .track_focus(&self.local_dialog_focus)
                .child(dialog)
                .focus_trap("onboarding-local-focus", &self.local_dialog_focus)
        });
        let toast = mumo_toast(
            ("onboarding-toast", self.toast.screen),
            self.toast.message.clone(),
            &p,
        )
        .on_dismiss(cx.listener(|this, _, _, cx| {
            this.toast.message = None;
            cx.notify();
        }));
        // Reserve the footer even on narrow windows and while the toast slides in or out.
        let toast = div()
            .absolute()
            .inset_0()
            .when(dialog.is_none() && local_dialog.is_none(), |slot| {
                slot.bottom(px(FOOTER_HEIGHT)).overflow_hidden()
            })
            .child(toast);
        let center_vertical = matches!(self.step, Step::Welcome | Step::Appearance);
        let content_max_w = if self.step == Step::Providers
            && self.editor.is_none()
            && self.local_setup.is_none()
        {
            px(660.)
        } else {
            px(560.)
        };
        let skip_disabled = self.is_any_busy();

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
                    if this.snapshot_dialog.is_some() {
                        this.close_snapshot_download(cx);
                        cx.stop_propagation();
                    } else if this.editor.is_some() {
                        this.back_from_editor(window, cx);
                        cx.stop_propagation();
                    } else if this.local_setup.is_some() {
                        this.back_from_local_setup(window, cx);
                        cx.stop_propagation();
                    }
                } else if key == "enter"
                    && this.focus.is_focused(window)
                    && this.editor.is_none()
                    && this.local_setup.is_none()
                    && this.snapshot_dialog.is_none()
                {
                    if this.step == Step::Ready {
                        this.finish(cx);
                    } else if match this.step {
                        Step::Providers => this.has_any_configured_provider(),
                        Step::Models => this.catalog.is_some(),
                        _ => true,
                    } {
                        let next = Step::from_index((this.step.index() + 1).min(4));
                        this.go_to_step(next, window, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .px(px(28.))
                    .pt(px(18.))
                    .pb(if header.is_some() { px(14.) } else { px(0.) })
                    .when(self.step != Step::Ready, |h| {
                        h.child(
                            div().absolute().top(px(8.)).right(px(18.)).child(
                                mumo_button(
                                    "ob-top-skip",
                                    ButtonVariant::Ghost,
                                    ButtonSize::Sm,
                                    &p,
                                )
                                .disabled(skip_disabled)
                                .child(ui_text!("onboarding.footer.skip"))
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.go_to_step(Step::Ready, window, cx);
                                    },
                                )),
                            ),
                        )
                    })
                    .when_some(header, |h, header_el| {
                        h.child(
                            div()
                                .w_full()
                                .max_w(content_max_w)
                                .mx_auto()
                                .child(header_el),
                        )
                    }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("onboarding-scroll")
                            .w_full()
                            .h_full()
                            .overflow_y_scroll()
                            .smooth_scroll(&self.scroll)
                            .child(
                                div()
                                    .w_full()
                                    .when(center_vertical, |d| d.min_h_full().justify_center())
                                    .flex()
                                    .flex_col()
                                    .px(px(28.))
                                    .py(px(14.))
                                    .child(
                                        div()
                                            .relative()
                                            .left(px(slide_x))
                                            .opacity(slide_t)
                                            .w_full()
                                            .max_w(content_max_w)
                                            .mx_auto()
                                            .child(step_body),
                                    ),
                            ),
                    )
                    .child(Scrollbar::vertical(&self.scroll)),
            )
            .child(footer)
            .children(dialog)
            .children(local_dialog)
            .child(toast)
            .children(self.chatgpt_welcome_dialog(cx))
    }
}

#[cfg(test)]
mod tests;
