//! Persistent, non-activating capture toolbar. The picker and hover help have their own HWND.

mod view;
use view::text_width;

mod native;
mod panel;

use super::hwnd_bridge::hwnd;
use anyhow::{Context as _, Result};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, Bounds, ClipboardItem, Context, Entity,
    FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Render,
    Styled, TextRun, Window, WindowControlArea, canvas, div, img, prelude::FluentBuilder as _, px,
    rgb,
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
    typography::{TextRole, TextRoleExt, ui_font},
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
                    if bar.is_none() {
                        match open_bar(
                            snapshot.clone(),
                            runtime.clone(),
                            selected.clone(),
                            colors.clone(),
                            cx,
                        )
                        .await
                        {
                            Ok(entity) => bar = Some(entity),
                            Err(error) => {
                                eprintln!("Could not create the capture toolbar: {error:#}");
                                continue;
                            }
                        }
                    }
                    if let Some(bar) = &bar {
                        if cx.update(|cx| bar.read(cx).panel.is_none())
                            && let Err(error) = open_panel(bar, colors.clone(), cx).await
                        {
                            eprintln!("Could not create the capture panel: {error:#}");
                        }
                        cx.update(|cx| bar.update(cx, |this, cx| this.event(other, cx)));
                    }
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

async fn open_bar(
    snapshot: Snapshot,
    runtime: Handle,
    selected: Select,
    colors: Colors,
    cx: &mut gpui_kit::AsyncApp,
) -> Result<Entity<Hud>> {
    let (_, bar) = cx
        .update(|cx| {
            gpui_kit::open_window(native::bar_options(), cx, move |window, cx| {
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
            })
        })
        .await?;
    let raw = cx.update(|cx| bar.read(cx).native);
    anyhow::ensure!(!raw.is_invalid(), "capture toolbar has no native window");
    native::prepare(raw)?;
    let (bar_sender, mut bar_events) = tokio::sync::mpsc::unbounded_channel();
    native::observe_bar(raw, bar_sender)?;
    snapshot::register_hud_hwnd(raw.0 as isize);
    let native_bar = bar.downgrade();
    cx.update(|cx| {
        cx.spawn(async move |cx| {
            while let Some(event) = bar_events.recv().await {
                if native_bar
                    .update(cx, |this, cx| match event {
                        native::BarEvent::PointerExit
                            if !native::pointer_in_client(this.native) =>
                        {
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
        .detach()
    });
    Ok(bar)
}

async fn open_panel(hud: &Entity<Hud>, colors: Colors, cx: &mut gpui_kit::AsyncApp) -> Result<()> {
    let bar = hud.downgrade();
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(native::options(native::TIP), cx, move |window, cx| {
                cx.new(|cx| Panel::new(bar, colors, window, cx))
            })
        })
        .await?;
    let native = window
        .update(cx, |_, window, _| hwnd(window))?
        .context("capture panel has no HWND")?;
    native::prepare(native)?;
    snapshot::register_panel_hwnd(native.0 as isize);
    cx.update(|cx| {
        hud.update(cx, |this, cx| {
            if !this.state.translated_text.is_empty() {
                view.update(cx, |view, cx| {
                    view.sync_translation(&this.state.translated_text, cx)
                });
            }
            this.panel = Some(PanelWindow {
                window,
                view,
                native,
            });
        })
    });
    Ok(())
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
        if let Some(command) = self.hovered
            && let Some(panel) = &self.panel
            && panel.view.read(cx).hint.as_ref() != self.hint(command).as_ref()
        {
            self.hide_tip(cx);
        }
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

    fn open_picker(&mut self, command: Command, activate: bool, cx: &mut Context<Self>) {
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
                match native::present_popup(
                    panel.native,
                    self.native,
                    anchor,
                    size,
                    native::PopupKind::Menu,
                    activate,
                ) {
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
        let Some(panel) = &self.panel else { return };
        let Some(hint) = self.hint(command) else {
            self.hide_tip(cx);
            return;
        };
        let Some(anchor) = self.anchors.borrow()[command as usize] else {
            return;
        };
        let mut width = text_width(
            &hint.label,
            TextRole::Tooltip.size(),
            FontWeight::NORMAL,
            window,
        ) + 24.;
        for key in &hint.keys {
            let key_width = text_width(
                key,
                TextRole::ControlCompact.size(),
                FontWeight::MEDIUM,
                window,
            );
            width += (key_width + 8.).max(20.);
        }
        if hint.keys.len() > 1 {
            let separator = text_width(
                "+",
                TextRole::ControlCompact.size(),
                FontWeight::NORMAL,
                window,
            );
            width += (hint.keys.len() - 1) as f32 * (separator + 8.);
        }
        let dimensions = (
            width.ceil().min(320.),
            if hint.keys.is_empty() { 32. } else { 36. },
        );
        self.hovered = Some(command);
        panel.view.update(cx, |view, cx| view.show_tip(hint, cx));
        if let Err(error) = native::present_popup(
            panel.native,
            self.native,
            anchor,
            dimensions,
            native::PopupKind::Tooltip,
            false,
        ) {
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
}
