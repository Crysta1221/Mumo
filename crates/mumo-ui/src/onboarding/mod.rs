mod appearance;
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
    StatefulInteractiveElement, Styled, Window, base::Scrollbar, div, prelude::FluentBuilder as _,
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
        ToastMessage, ToastTone, assistant_avatar, mumo_button, mumo_icon_button, mumo_toast,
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
            Self::Welcome => "Mumo へようこそ",
            Self::Appearance => "外観",
            Self::Providers => "プロバイダー",
            Self::Models => "モデル",
            Self::Ready => "設定完了",
        }
    }
}

pub enum OnboardingEvent {
    Changed(SettingsChange),
    Completed,
}

pub fn should_show_onboarding(paths: &AppPaths, store: &SettingsStore) -> bool {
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
    model_pickers: [Entity<ListPopoverList>; 4],
    ocr: Option<OcrStatus>,
    snapshot_dialog: Option<SnapshotDownloadDialog>,
    toast: Option<ToastMessage>,
    toast_seq: u64,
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
            model_pickers,
            ocr: None,
            snapshot_dialog: None,
            toast: None,
            toast_seq: 0,
            scroll: ScrollHandle::new(),
            focus,
        };
        view.load_ocr_status(cx);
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
    ) {
        if let Err(err) = self.store.patch(edit) {
            self.show_error(format!("設定の保存に失敗しました: {err}"), cx);
            return;
        }
        cx.emit(OnboardingEvent::Changed(change));
        cx.notify();
    }

    pub(super) fn show_status(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        self.toast = Some(ToastMessage {
            id: self.toast_seq,
            tone: ToastTone::Success,
            text: text.into(),
            title: None,
        });
        cx.notify();
    }

    pub(super) fn show_error(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        self.toast = Some(ToastMessage {
            id: self.toast_seq,
            tone: ToastTone::Error,
            text: text.into(),
            title: None,
        });
        cx.notify();
    }

    pub(super) fn go_to_step(&mut self, next: Step, window: &mut Window, cx: &mut Context<Self>) {
        if next == self.step {
            return;
        }
        let now = Instant::now();
        self.step_dir = if next.index() >= self.step.index() {
            1.0
        } else {
            -1.0
        };
        self.step = next;
        self.max_visited = self.max_visited.max(next.index());
        self.step_started_at = Some(now);
        self.welcome_started_at = None;
        self.editor = None;
        self.scroll.set_offset(gpui_kit::point(px(0.), px(0.)));

        let duration = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            DOT_DURATION
        };
        for (i, dot) in self.dot_widths.iter_mut().enumerate() {
            let target = if i == next.index() { 24.0 } else { 7.0 };
            dot.retarget([target], now, duration, EASE_SETTLE);
        }
        let _ = window;
        cx.notify();
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let _ = self.store.patch(|s| {
            s.extra.insert("onboardingCompleted".into(), json!(true));
        });
        cx.emit(OnboardingEvent::Completed);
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
                        mumo_icon_button("ob-ed-back", I::ArrowLeft, "戻る", ButtonSize::Icon, &p)
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.editor = None;
                                cx.notify();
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

    fn render_footer(
        &self,
        now: Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
            let clickable = i <= self.max_visited && !active && self.editor.is_none();
            let dot_bg: gpui_kit::Hsla = if active {
                rgb(p.primary.rgb()).into()
            } else if done {
                rgb(p.status.good.color.rgb()).into()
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
                        d.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| {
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
            mumo_button("ob-bottom-ed-back", ButtonVariant::Ghost, ButtonSize::Default, &p)
                .disabled(ed.is_busy())
                .child(icon(I::ArrowLeft, 15.))
                .child("戻る")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.editor = None;
                    cx.notify();
                }))
                .into_any_element()
        } else {
            mumo_button("ob-prev", ButtonVariant::Ghost, ButtonSize::Default, &p)
                .child(icon(I::ArrowLeft, 15.))
                .child("戻る")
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
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    mumo_button(
                        "ob-provider-test",
                        ButtonVariant::Outline,
                        ButtonSize::Default,
                        &p,
                    )
                    .disabled(busy)
                    .child(if ed.testing { "テスト中…" } else { "接続テスト" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.test_onboarding_provider(cx);
                    })),
                )
                .child(
                    mumo_button(
                        "ob-provider-next",
                        ButtonVariant::Default,
                        ButtonSize::Default,
                        &p,
                    )
                    .disabled(busy)
                    .child(if ed.saving { "保存中…" } else { "次へ" })
                    .when(!ed.saving, |b| b.child(icon(I::ArrowRight, 14.)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_provider_and_advance(window, cx);
                    })),
                )
                .into_any_element()
        } else {
            match self.step {
                Step::Welcome => div().into_any_element(),
                Step::Appearance | Step::Models => {
                    mumo_button("ob-next", ButtonVariant::Default, ButtonSize::Default, &p)
                        .child("次へ")
                        .child(icon(I::ArrowRight, 14.))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let next = Step::from_index((this.step.index() + 1).min(4));
                            this.go_to_step(next, window, cx);
                        }))
                        .into_any_element()
                }
                Step::Providers => {
                    let has_providers = !list_providers(&self.paths).is_empty();
                    if has_providers {
                        mumo_button("ob-next", ButtonVariant::Default, ButtonSize::Default, &p)
                            .child("次へ")
                            .child(icon(I::ArrowRight, 14.))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.go_to_step(Step::Models, window, cx);
                            }))
                            .into_any_element()
                    } else {
                        mumo_button("ob-next-skip", ButtonVariant::Ghost, ButtonSize::Default, &p)
                            .child("スキップ")
                            .child(icon(I::ArrowRight, 14.))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.go_to_step(Step::Models, window, cx);
                            }))
                            .into_any_element()
                    }
                }
                Step::Ready => {
                    mumo_button("ob-finish", ButtonVariant::Default, ButtonSize::Lg, &p)
                        .child("Mumo を開く")
                        .child(icon(I::ArrowRight, 14.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.finish(cx);
                        }))
                        .into_any_element()
                }
            }
        };

        div()
            .flex_shrink_0()
            .h(px(58.))
            .px(px(24.))
            .pb(px(10.))
            .grid()
            .grid_cols(3)
            .items_center()
            .child(div().flex().justify_start().child(left))
            .child(div().flex().justify_center().child(dots))
            .child(div().flex().justify_end().child(right))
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
            Step::Providers => self.render_providers(cx),
            Step::Models => self.render_models(window, cx),
            Step::Ready => self.render_ready(cx),
        };
        let footer = self.render_footer(now, window, cx);
        let dialog = self.render_snapshot_dialog(cx);
        let toast = mumo_toast("onboarding-toast", self.toast.clone(), &p).on_dismiss(cx.listener(
            |this, _, _, cx| {
                this.toast = None;
                cx.notify();
            },
        ));
        let center_vertical = matches!(self.step, Step::Welcome | Step::Appearance);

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
                if key == "escape" {
                    if this.snapshot_dialog.is_some() {
                        if !this.is_snapshot_download_active() {
                            this.snapshot_dialog = None;
                            cx.notify();
                        }
                        cx.stop_propagation();
                    } else if let Some(ed) = &this.editor
                        && !ed.is_busy()
                    {
                        this.editor = None;
                        cx.notify();
                        cx.stop_propagation();
                    }
                } else if key == "enter"
                    && this.editor.is_none()
                    && this.snapshot_dialog.is_none()
                {
                    if this.step == Step::Ready {
                        this.finish(cx);
                    } else {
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
                            div()
                                .absolute()
                                .top(px(8.))
                                .right(px(18.))
                                .child(
                                    mumo_button(
                                        "ob-top-skip",
                                        ButtonVariant::Ghost,
                                        ButtonSize::Sm,
                                        &p,
                                    )
                                    .child("スキップ")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.finish(cx);
                                    })),
                                ),
                        )
                    })
                    .when_some(header, |h, header_el| {
                        h.child(div().w_full().max_w(px(560.)).mx_auto().child(header_el))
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
                                            .max_w(px(560.))
                                            .mx_auto()
                                            .child(step_body),
                                    ),
                            ),
                    )
                    .child(Scrollbar::vertical(&self.scroll)),
            )
            .child(footer)
            .children(dialog)
            .child(toast)
    }
}
