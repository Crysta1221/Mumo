//! Persistent, non-activating capture toolbar. The picker and hover help have their own HWND.

mod native;
mod panel;

use super::hwnd_bridge::hwnd;
use anyhow::{Context as _, Result};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, Bounds, ClipboardItem, Context, Entity,
    FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Render,
    Styled, TextRun, Window, WindowControlArea, canvas, div, font, img,
    prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{
    snapshot::{
        self, Snapshot, UiEvent,
        state::{SnapshotHudError, SnapshotHudState, SnapshotModelOption},
    },
    theme::ThemePalette,
};
use mumo_ui::{
    assets::{PhosphorIcon as I, color_logo_image, icon, mono_logo_svg, spinning_svg},
    components::{ButtonSize, ButtonVariant, ToastMessage, ToastTone, mumo_button, mumo_toast},
    motion::{hover_strong_bg, rgba_alpha},
};
use panel::{Hint, LanguageSide, Panel};
use std::{cell::RefCell, rc::Rc, time::Duration};
use tokio::{runtime::Handle, sync::mpsc::UnboundedReceiver};
use windows::Win32::Foundation::HWND;

type Colors = Rc<dyn Fn(&App) -> ThemePalette>;
pub(crate) enum Selection {
    Model(String),
    ShortcutUnavailable(String),
    Languages { source: String, target: String },
}

type Select = Rc<dyn Fn(Selection, &mut App)>;
type AnchorMap = Rc<RefCell<[Option<Bounds<Pixels>>; Command::Close as usize + 1]>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Model,
    Languages,
    Translate,
    Reselect,
    Peek,
    Translation,
    Copy,
    Close,
}

struct PanelWindow {
    window: AnyWindowHandle,
    view: Entity<Panel>,
    native: HWND,
}

struct Hud {
    snapshot: Snapshot,
    runtime: Handle,
    state: SnapshotHudState,
    colors: Colors,
    selected: Select,
    native: HWND,
    panel: Option<PanelWindow>,
    anchors: AnchorMap,
    hovered: Option<Command>,
    copied: bool,
    copy_reset: Option<gpui_kit::Task<()>>,
    toast: Option<ToastMessage>,
    toast_seq: u64,
    position_pinned: bool,
}

pub(crate) fn install(
    snapshot: Snapshot,
    mut events: UnboundedReceiver<UiEvent>,
    runtime: Handle,
    selected: impl Fn(Selection, &mut App) + 'static,
    colors: impl Fn(&App) -> ThemePalette + 'static,
    cx: &mut App,
) -> Result<()> {
    let colors: Colors = Rc::new(colors);
    let selected: Select = Rc::new(selected);
    cx.on_app_quit(|_| {
        snapshot::shutdown();
        async {}
    })
    .detach();
    cx.spawn(async move |cx| {
        let mut bar: Option<Entity<Hud>> = None;
        while let Some(event) = events.recv().await {
            let event = match event {
                UiEvent::SetupRequired {
                    missing_ocr,
                    missing_model,
                } => {
                    let message = match (missing_ocr, missing_model) {
                        (true, true) => {
                            mumo_ui::ui_text!("workspace.window.snapshot_preflight.missing_both")
                        }
                        (true, false) => {
                            mumo_ui::ui_text!("workspace.window.snapshot_preflight.missing_ocr")
                        }
                        _ => mumo_ui::ui_text!("workspace.window.snapshot_preflight.missing_model"),
                    };
                    let mut state = snapshot::snapshot_hud_state(&snapshot);
                    state.error = Some(SnapshotHudError::Message(message.to_owned()));
                    UiEvent::ShowSelection {
                        state,
                        preserve_position: false,
                    }
                }
                event => event,
            };
            match event {
                UiEvent::MainThread(job) => job(),
                UiEvent::ShortcutUnavailable(keys) => {
                    cx.update(|cx| selected(Selection::ShortcutUnavailable(keys), cx))
                }
                UiEvent::CopySelectedText(text) => {
                    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text)));
                }
                UiEvent::ModelSelected(model) => {
                    cx.update(|cx| selected(Selection::Model(model), cx))
                }
                other @ (UiEvent::ShowSelection { .. }
                | UiEvent::ShowRegion { .. }
                | UiEvent::Visible(true)) => {
                    cx.update(|cx| {
                        if bar.is_none() {
                            match open_bar(
                                snapshot.clone(),
                                runtime.clone(),
                                selected.clone(),
                                colors.clone(),
                                cx,
                            ) {
                                Ok(entity) => bar = Some(entity),
                                Err(error) => {
                                    eprintln!("Could not create the capture toolbar: {error:#}");
                                    return;
                                }
                            }
                        }
                        if let Some(bar) = &bar {
                            bar.update(cx, |this, cx| this.event(other, cx));
                        }
                    });
                }
                other => {
                    if let Some(bar) = &bar {
                        cx.update(|cx| bar.update(cx, |this, cx| this.event(other, cx)));
                    }
                }
            }
        }
    })
    .detach();
    Ok(())
}

fn open_bar(
    snapshot: Snapshot,
    runtime: Handle,
    selected: Select,
    colors: Colors,
    cx: &mut App,
) -> Result<Entity<Hud>> {
    let (_, bar) = gpui_kit::open_window(native::bar_options(), cx, |window, cx| {
        let native = hwnd(window).unwrap_or_default();
        cx.new(|_| Hud {
            state: snapshot::snapshot_hud_state(&snapshot),
            snapshot: snapshot.clone(),
            runtime,
            colors: colors.clone(),
            selected: selected.clone(),
            native,
            panel: None,
            anchors: Rc::default(),
            hovered: None,
            copied: false,
            copy_reset: None,
            toast: None,
            toast_seq: 0,
            position_pinned: false,
        })
    })?;
    let raw = bar.read(cx).native;
    anyhow::ensure!(!raw.is_invalid(), "capture toolbar has no native window");
    native::prepare(raw)?;
    let (bar_sender, mut bar_events) = tokio::sync::mpsc::unbounded_channel();
    native::observe_bar(raw, bar_sender)?;
    snapshot::register_hud_hwnd(raw.0 as isize);
    let native_bar = bar.downgrade();
    cx.spawn(async move |cx| {
        while let Some(event) = bar_events.recv().await {
            if native_bar
                .update(cx, |this, cx| match event {
                    native::BarEvent::PointerExit if !native::pointer_in_client(this.native) => {
                        this.hide_tip(cx);
                    }
                    native::BarEvent::MoveFinished => {
                        this.position_pinned = true;
                        this.dismiss(cx);
                    }
                    _ => {}
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
    Ok(bar)
}

impl Hud {
    fn notify_error(&mut self, error: Option<&SnapshotHudError>, cx: &mut Context<Self>) {
        let Some(error) = error else {
            self.toast = None;
            return;
        };
        let text = match error {
            SnapshotHudError::Message(message) => message.clone(),
            SnapshotHudError::IncompleteTranslation { .. } => {
                mumo_ui::ui_text!("shell.hud.incomplete_translation").to_owned()
            }
        };
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let id = self.toast_seq;
        self.toast = Some(ToastMessage {
            id,
            tone: ToastTone::Error,
            text,
            title: None,
        });
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            let _ = view.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|toast| toast.id == id) {
                    this.dismiss_toast(cx);
                }
            });
        })
        .detach();
    }

    fn dismiss_toast(&mut self, cx: &mut Context<Self>) {
        self.toast = None;
        let _ = native::resize_bar(self.native, false, false);
        cx.notify();
    }

    fn update_state(&mut self, state: SnapshotHudState, cx: &mut Context<Self>) {
        if state.error != self.state.error {
            self.notify_error(state.error.as_ref(), cx);
        }
        if state.translated_text != self.state.translated_text
            && let Some(panel) = &self.panel
        {
            panel.view.update(cx, |view, cx| {
                view.sync_translation(&state.translated_text, cx)
            });
        }
        self.state = state;
    }

    fn event(&mut self, event: UiEvent, cx: &mut Context<Self>) {
        let result = match event {
            UiEvent::ShowSelection {
                state,
                preserve_position,
            } => {
                self.update_state(state, cx);
                self.dismiss(cx);
                let error = self.toast.is_some();
                if preserve_position {
                    native::resize_bar(self.native, error, true)
                } else {
                    self.position_pinned = false;
                    native::present_bar(self.native, None, error)
                }
            }
            UiEvent::ShowRegion { region, state } => {
                self.update_state(state, cx);
                self.dismiss(cx);
                let error = self.toast.is_some();
                if self.position_pinned {
                    native::resize_bar(self.native, error, true)
                } else {
                    native::present_bar(self.native, Some(region), error)
                }
            }
            UiEvent::Visible(true) => native::resize_bar(self.native, self.toast.is_some(), true),
            UiEvent::Close | UiEvent::Visible(false) => {
                self.dismiss(cx);
                self.dismiss_toast(cx);
                native::visibility(self.native, false);
                Ok(())
            }
            UiEvent::Collapse => {
                self.dismiss(cx);
                Ok(())
            }
            UiEvent::Updated(state) => {
                let old_error = self.toast.is_some();
                let show_translation = self.state.translating
                    && !state.translating
                    && !state.peeking
                    && state.has_translation
                    && !snapshot::snapshot_has_inline_translation()
                    && self
                        .panel
                        .as_ref()
                        .is_none_or(|panel| panel.view.read(cx).mode.picker().is_none());
                self.update_state(state, cx);
                let resized = if old_error != self.toast.is_some() {
                    native::resize_bar(self.native, self.toast.is_some(), false)
                } else {
                    Ok(())
                };
                if show_translation {
                    self.open_picker(Command::Translation, false, cx);
                }
                resized
            }
            UiEvent::MainThread(_)
            | UiEvent::ModelSelected(_)
            | UiEvent::CopySelectedText(_)
            | UiEvent::SetupRequired { .. }
            | UiEvent::ShortcutUnavailable(_) => {
                unreachable!()
            }
        };
        if let Err(error) = result {
            eprintln!("Could not position the capture toolbar: {error}");
        }
        cx.notify();
    }

    fn dismiss(&mut self, cx: &mut App) {
        self.hovered = None;
        if let Some(panel) = &self.panel {
            panel.view.update(cx, |view, cx| view.hide(cx));
            native::visibility(panel.native, false);
        }
        snapshot::set_hud_expanded(&self.snapshot, false);
    }

    fn ensure_panel(&mut self, cx: &mut Context<Self>) -> bool {
        if self.panel.is_some() {
            return true;
        }
        let bar = cx.weak_entity();
        let colors = self.colors.clone();
        let opened = (|| -> Result<PanelWindow> {
            let (window, view) =
                gpui_kit::open_window(native::options(native::TIP), cx, |window, cx| {
                    cx.new(|cx| Panel::new(bar, colors, window, cx))
                })?;
            let native = window
                .update(cx, |_, window, _| hwnd(window))?
                .context("capture panel has no HWND")?;
            native::prepare(native)?;
            snapshot::register_panel_hwnd(native.0 as isize);
            Ok(PanelWindow {
                window,
                view,
                native,
            })
        })();
        match opened {
            Ok(panel) => {
                if !self.state.translated_text.is_empty() {
                    panel.view.update(cx, |view, cx| {
                        view.sync_translation(&self.state.translated_text, cx)
                    });
                }
                self.panel = Some(panel);
                true
            }
            Err(error) => {
                eprintln!("Could not create the capture panel: {error:#}");
                false
            }
        }
    }

    fn open_picker(&mut self, command: Command, activate: bool, cx: &mut Context<Self>) {
        if !self.ensure_panel(cx) {
            return;
        }
        let Some(panel) = &self.panel else { return };
        let Some(anchor) = self.anchors.borrow()[command as usize] else {
            return;
        };
        if panel.view.read(cx).mode.picker() == Some(command) {
            self.dismiss(cx);
        } else {
            let size = panel.window.update(cx, |_, window, cx| {
                let height = panel.view.update(cx, |view, cx| {
                    view.show_picker(command, &self.state, window, cx)
                });
                let width = if command == Command::Translation {
                    native::TRANSLATION_WIDTH
                } else {
                    native::MENU_WIDTH
                };
                (width, height)
            });
            if let Ok(size) = size {
                match native::present_popup(panel.native, self.native, anchor, size, true, activate)
                {
                    Ok(()) => {
                        if activate {
                            let _ = panel.window.update(cx, |_, window, cx| {
                                panel.view.update(cx, |view, cx| view.focus(window, cx));
                            });
                        }
                        snapshot::set_hud_expanded(&self.snapshot, true);
                    }
                    Err(error) => {
                        panel.view.update(cx, |view, cx| view.hide(cx));
                        eprintln!("Could not show the capture picker: {error}");
                    }
                }
            }
        }
        cx.notify();
    }

    fn active_model(&self) -> Option<&SnapshotModelOption> {
        let active = self.state.active_model_ref.as_deref()?;
        self.state
            .available_models
            .iter()
            .find(|model| model.ref_id == active)
    }

    fn hide_tip(&mut self, cx: &mut App) {
        self.hovered = None;
        if let Some(panel) = &self.panel {
            panel.view.update(cx, |view, cx| view.close_tip(cx));
        }
    }

    fn hint(&self, command: Command) -> Option<Hint> {
        let label = match command {
            Command::Model => self
                .active_model()
                .map(|model| model.name.clone().into())
                .unwrap_or_else(|| mumo_ui::ui_text!("shell.hud.model_placeholder").into()),
            Command::Languages => mumo_ui::i18n::format_named(
                mumo_ui::ui_text!("shell.hud.language_pair"),
                &[
                    (
                        "source",
                        &mumo_ui::i18n::language_label_by_name(&self.state.source_lang_name),
                    ),
                    (
                        "target",
                        &mumo_ui::i18n::language_label_by_name(&self.state.target_lang_name),
                    ),
                ],
            )
            .into(),
            Command::Translate if self.state.translating => {
                mumo_ui::ui_text!("common.translating").into()
            }
            Command::Reselect if self.state.selecting => return None,
            Command::Translation if snapshot::snapshot_translation_needs_reader() => {
                mumo_ui::ui_text!("shell.hud.show_unplaced_translation").into()
            }
            _ => command.label().into(),
        };
        let keys = match command {
            Command::Peek => self
                .state
                .peek_hotkey
                .split('+')
                .map(str::trim)
                .filter(|key| !key.is_empty())
                .map(str::to_owned)
                .collect(),
            Command::Close => vec!["Esc".into()],
            _ => Vec::new(),
        };
        Some(Hint { label, keys })
    }

    fn tooltip(&mut self, command: Command, window: &Window, cx: &mut Context<Self>) {
        if self.hovered == Some(command)
            || self
                .panel
                .as_ref()
                .is_some_and(|panel| panel.view.read(cx).mode.picker().is_some())
        {
            return;
        }
        if !self.ensure_panel(cx) {
            return;
        }
        let Some(panel) = &self.panel else { return };
        let Some(hint) = self.hint(command) else {
            self.hide_tip(cx);
            return;
        };
        let Some(anchor) = self.anchors.borrow()[command as usize] else {
            return;
        };
        let mut width = text_width(&hint.label, 12., FontWeight::NORMAL, window) + 24.;
        for key in &hint.keys {
            width += (text_width(key, 12., FontWeight::MEDIUM, window) + 8.).max(20.);
        }
        width += hint.keys.len().saturating_sub(1) as f32 * 14.;
        let dimensions = (
            width.ceil().min(320.),
            if hint.keys.is_empty() { 32. } else { 36. },
        );
        self.hovered = Some(command);
        panel.view.update(cx, |view, cx| view.show_tip(hint, cx));
        if let Err(error) =
            native::present_popup(panel.native, self.native, anchor, dimensions, false, false)
        {
            self.hovered = None;
            panel.view.update(cx, |view, cx| view.hide(cx));
            eprintln!("Could not show the capture tooltip: {error}");
        }
    }

    fn select_model(&mut self, id: String, cx: &mut Context<Self>) {
        let service = self.snapshot.clone();
        let job = self
            .runtime
            .spawn(snapshot::snapshot_set_model(service, id));
        self.track_result(job, cx);
        cx.notify();
    }

    fn select_language(&mut self, side: LanguageSide, id: String, cx: &mut Context<Self>) {
        let lang = match side {
            LanguageSide::Source => &mut self.state.source_lang_name,
            LanguageSide::Target => &mut self.state.target_lang_name,
        };
        if *lang != id {
            *lang = id;
            (self.selected)(
                Selection::Languages {
                    source: self.state.source_lang_name.clone(),
                    target: self.state.target_lang_name.clone(),
                },
                cx,
            );
            cx.notify();
        }
    }

    fn track_result(
        &self,
        job: tokio::task::JoinHandle<Result<(), String>>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |view, cx| {
            if let Ok(Err(error)) = job.await {
                let _ = view.update(cx, |this, cx| {
                    this.notify_error(Some(&SnapshotHudError::Message(error)), cx);
                    let _ = native::resize_bar(this.native, true, false);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn invoke(&mut self, command: Command, cx: &mut Context<Self>) {
        if matches!(
            command,
            Command::Model | Command::Languages | Command::Translation
        ) {
            self.open_picker(command, true, cx);
            return;
        }
        self.dismiss(cx);
        if command == Command::Copy {
            let text = snapshot::snapshot_copy_text(&self.snapshot);
            if !text.is_empty() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.copied = true;
                let timer = cx.background_executor().timer(Duration::from_millis(1800));
                self.copy_reset = Some(cx.spawn(async move |view, cx| {
                    timer.await;
                    let _ = view.update(cx, |this, cx| {
                        this.copied = false;
                        cx.notify();
                    });
                }));
                cx.notify();
            }
            return;
        }
        let snapshot = self.snapshot.clone();
        let job = self.runtime.spawn(async move {
            match command {
                Command::Translate => snapshot::snapshot_trigger_translate(snapshot).await,
                Command::Reselect => snapshot::snapshot_reselect(snapshot).await,
                Command::Peek => snapshot::snapshot_toggle_peek(snapshot).await.map(|_| ()),
                Command::Close => snapshot::snapshot_close(snapshot).await,
                _ => unreachable!(),
            }
        });
        self.track_result(job, cx);
    }

    fn trigger(&self, command: Command, child: impl IntoElement) -> impl IntoElement {
        let anchors = self.anchors.clone();
        div()
            .id(("capture-trigger", command as usize))
            .relative()
            .min_w_0()
            .child(child)
            .child(
                canvas(
                    move |bounds, _, _| anchors.borrow_mut()[command as usize] = Some(bounds),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
    }

    fn picker_open(&self, command: Command, cx: &App) -> bool {
        self.panel
            .as_ref()
            .is_some_and(|panel| panel.view.read(cx).mode.picker() == Some(command))
    }

    fn model_button(&self, p: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let command = Command::Model;
        self.trigger(
            command,
            mumo_button("capture-model", ButtonVariant::Ghost, ButtonSize::IconSm, p)
                .bg(rgba_alpha(p.muted, 0.7))
                .text_color(rgb(p.muted_foreground.rgb()))
                .when(self.picker_open(command, cx), |btn| {
                    btn.bg(hover_strong_bg(p))
                })
                .accessibility_label(command.label())
                .child(model_icon(self.active_model(), p))
                .on_click(cx.listener(move |this, _, _, cx| this.invoke(command, cx))),
        )
    }

    fn language_button(&self, p: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let command = Command::Languages;
        self.trigger(
            command,
            mumo_button(
                "capture-languages",
                ButtonVariant::Ghost,
                ButtonSize::IconSm,
                p,
            )
            .text_color(rgb(p.foreground.rgb()))
            .when(self.picker_open(command, cx), |btn| {
                btn.bg(hover_strong_bg(p))
            })
            .accessibility_label(command.label())
            .child(icon(I::Globe, 16.))
            .on_click(cx.listener(move |this, _, _, cx| this.invoke(command, cx))),
        )
    }

    fn action(
        &self,
        command: Command,
        glyph: I,
        p: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let disabled = match command {
            Command::Reselect => self.state.selecting,
            Command::Peek | Command::Translation | Command::Copy => {
                self.state.selecting || !self.state.has_translation
            }
            _ => false,
        };
        let active = (command == Command::Reselect && self.state.selecting)
            || (command == Command::Peek && self.state.peeking)
            || (command == Command::Translation
                && (self.picker_open(command, cx)
                    || (!disabled && snapshot::snapshot_translation_needs_reader())));
        let button = mumo_button(
            ("capture-action", command as usize),
            if command == Command::Close {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Ghost
            },
            ButtonSize::IconSm,
            p,
        )
        .accessibility_label(command.label())
        .text_color(rgb(p.foreground.rgb()))
        .disabled(disabled)
        .opacity(if disabled { 0.5 } else { 1. })
        .when(active, |btn| {
            btn.bg(rgb(p.accent.rgb()))
                .text_color(rgb(p.accent_foreground.rgb()))
        })
        .child(icon(glyph, 16.))
        .on_click(cx.listener(move |this, _, _, cx| this.invoke(command, cx)));
        self.trigger(command, button)
    }
}

impl Command {
    fn label(self) -> &'static str {
        match self {
            Self::Model => mumo_ui::ui_text!("shell.hud.model_accessible"),
            Self::Languages => mumo_ui::ui_text!("shell.hud.language_accessible"),
            Self::Translate => mumo_ui::ui_text!("common.translate"),
            Self::Reselect => mumo_ui::ui_text!("shell.render.region"),
            Self::Peek => mumo_ui::ui_text!("shell.hud.toggle_peek"),
            Self::Translation => mumo_ui::ui_text!("shell.hud.show_translation"),
            Self::Copy => mumo_ui::ui_text!("shell.render.translation_copy"),
            Self::Close => mumo_ui::ui_text!("common.close"),
        }
    }
}

impl Render for Hud {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = (self.colors)(cx);
        let surface = native::client_size(self.native).unwrap_or(window.viewport_size());
        let compact = surface.width < native::COMPACT_WIDTH;
        let can_translate =
            self.state.has_region && !self.state.selecting && !self.state.translating;
        let translate_label = if self.state.translating {
            mumo_ui::ui_text!("common.translating")
        } else {
            Command::Translate.label()
        };
        let translate = mumo_button(
            "capture-translate",
            ButtonVariant::Default,
            if compact {
                ButtonSize::Icon
            } else {
                ButtonSize::Default
            },
            &p,
        )
        .when(!compact, |btn| btn.min_w(px(96.)))
        .accessibility_label(translate_label)
        .disabled(!can_translate)
        .opacity(if can_translate { 1. } else { 0.5 })
        .child(if self.state.translating && !cx.reduce_motion() {
            spinning_svg(
                "circle-notch",
                16.,
                1000,
                rgb(p.primary_foreground.rgb()).into(),
            )
            .into_any_element()
        } else {
            icon(
                if self.state.translating {
                    I::CircleNotch
                } else {
                    I::Translate
                },
                16.,
            )
            .into_any_element()
        })
        .when(!compact, |btn| btn.child(translate_label))
        .on_click(cx.listener(|this, _, _, cx| this.invoke(Command::Translate, cx)));
        let translate = self.trigger(Command::Translate, translate);
        let left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(if compact { 2. } else { 4. }))
            .child(
                div()
                    .id("capture-drag")
                    .w(px(20.))
                    .h(px(32.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .window_control_area(WindowControlArea::Drag)
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(icon(I::DotsSixVertical, 16.))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.dismiss(cx)),
                    ),
            )
            .child(self.model_button(&p, cx))
            .child(self.language_button(&p, cx))
            .when(compact, |group| {
                group.child(self.action(Command::Reselect, I::Crop, &p, cx))
            });
        let actions = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(2.))
            .when(!compact, |group| {
                group.child(self.action(Command::Reselect, I::Crop, &p, cx))
            })
            .child(self.action(
                Command::Peek,
                if self.state.peeking {
                    I::EyeSlash
                } else {
                    I::Eye
                },
                &p,
                cx,
            ))
            .child(self.action(Command::Translation, I::TextAa, &p, cx))
            .child(self.action(
                Command::Copy,
                if self.copied { I::Check } else { I::Copy },
                &p,
                cx,
            ));
        let toolbar = div()
            .w_full()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(if compact { 4. } else { 8. }))
            .px(px(if compact { 4. } else { 8. }))
            .py(px(6.))
            .rounded_full()
            .bg(rgba_alpha(p.card, 0.95))
            .border_1()
            .border_color(rgb(p.border.rgb()))
            .shadow_lg()
            .child(left)
            .child(translate)
            .child(
                actions.child(
                    div()
                        .flex_shrink_0()
                        .ml(px(if compact { 4. } else { 10. }))
                        .child(self.action(Command::Close, I::X, &p, cx)),
                ),
            );
        div()
            .id("capture-hud")
            .w(surface.width)
            .h(surface.height)
            .on_mouse_move(
                cx.listener(|this, event: &gpui_kit::MouseMoveEvent, window, cx| {
                    let command = if event.pressed_button.is_none() {
                        [
                            Command::Model,
                            Command::Languages,
                            Command::Translate,
                            Command::Reselect,
                            Command::Peek,
                            Command::Copy,
                            Command::Close,
                        ]
                        .into_iter()
                        .find(|&command| {
                            this.anchors.borrow()[command as usize]
                                .is_some_and(|bounds| bounds.contains(&event.position))
                        })
                    } else {
                        None
                    };
                    if let Some(command) = command {
                        this.tooltip(command, window, cx);
                    } else if this.hovered.is_some() {
                        this.hide_tip(cx);
                    }
                }),
            )
            .on_mouse_exit(cx.listener(|this, _, _, cx| this.hide_tip(cx)))
            .capture_key_down(
                cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.invoke(Command::Close, cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }),
            )
            .flex()
            .flex_col()
            .items_center()
            .px(px(8.))
            .pt(px(4.))
            .gap(px(6.))
            .font_family("Figtree")
            .text_color(rgb(p.card_foreground.rgb()))
            .relative()
            .child(toolbar)
            .child(
                mumo_toast("capture-error-toast", self.toast.clone(), &p)
                    .bottom_offset(12.)
                    .on_dismiss(cx.listener(|this, _, _, cx| this.dismiss_toast(cx))),
            )
    }
}

fn model_icon(model: Option<&SnapshotModelOption>, p: &ThemePalette) -> AnyElement {
    let kind = model.map(|model| model.kind.as_str());
    let muted = rgb(p.muted_foreground.rgb());
    match kind {
        Some("gemini") => {
            if let Some(image) = color_logo_image("gemini-color", 32) {
                return img(image).size(px(16.)).flex_shrink_0().into_any_element();
            }
        }
        Some("anthropic") => {
            if let Some(image) = color_logo_image("claude-color", 32) {
                return img(image).size(px(16.)).flex_shrink_0().into_any_element();
            }
        }
        Some("openai") => {
            return mono_logo_svg("logos/openai.svg", 16., muted.into()).into_any_element();
        }
        Some("groq") => {
            return mono_logo_svg("logos/groq.svg", 16., muted.into()).into_any_element();
        }
        Some("xai") => return mono_logo_svg("logos/xai.svg", 16., muted.into()).into_any_element(),
        Some("ollama") => return icon(I::HardDrives, 16.).into_any_element(),
        _ => {}
    }
    icon(I::Plug, 16.).into_any_element()
}

fn text_width(text: &str, size: f32, weight: FontWeight, window: &Window) -> f32 {
    let mut font = font("Figtree");
    font.weight = weight;
    let run = TextRun {
        len: text.len(),
        font,
        color: window.text_style().color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(text.to_owned().into(), px(size), &[run], None)
            .width,
    )
}
