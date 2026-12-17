use super::{Colors, Command, Hud, hwnd, native};
use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window,
    div, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{
    language::{AUTOMATIC, LANGUAGES},
    snapshot::{self, state::SnapshotHudState},
};
use mumo_ui::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, ListPopoverList, ListPopoverSelected, PhosphorIconLead,
        PopoverItem, PopoverLeading, mumo_button, tooltip::keycaps,
    },
    motion::{EASE_OUT, EASE_SETTLE, PresenceState, PresenceTiming, mix, rgba_alpha},
    typography::{TextRole, TextRoleExt, ui_font},
};
use std::time::Instant;

const PICKER_IN: PresenceTiming = PresenceTiming::new(180, EASE_SETTLE);
const PICKER_OUT: PresenceTiming = PresenceTiming::new(130, EASE_OUT);
const PICKER_REDUCED: PresenceTiming = PresenceTiming::new(120, EASE_OUT);
const LANGUAGE_PAIR_HEIGHT: f32 = 104.;
const TRANSLATION_HEIGHT: f32 = 280.;

const TIP_IN: PresenceTiming = PresenceTiming::new(140, EASE_SETTLE);
const TIP_REDUCED: PresenceTiming = PresenceTiming::new(100, EASE_OUT);
const TIP_OUT: PresenceTiming = PresenceTiming::new(100, EASE_OUT);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LanguageSide {
    Source,
    Target,
}

impl LanguageSide {
    fn label(self) -> &'static str {
        match self {
            Self::Source => mumo_ui::ui_text!("shell.hud.language_source"),
            Self::Target => mumo_ui::ui_text!("shell.hud.language_target"),
        }
    }

    fn name(self, state: &SnapshotHudState) -> &str {
        match self {
            Self::Source => &state.source_lang_name,
            Self::Target => &state.target_lang_name,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PanelMode {
    Hidden,
    Tip,
    ModelPicker,
    Translation,
    LanguagePair(LanguageSide),
    LanguageList(LanguageSide),
}

impl PanelMode {
    pub(super) fn picker(self) -> Option<Command> {
        match self {
            Self::Hidden | Self::Tip => None,
            Self::ModelPicker => Some(Command::Model),
            Self::Translation => Some(Command::Translation),
            Self::LanguagePair(_) | Self::LanguageList(_) => Some(Command::Languages),
        }
    }
}

#[derive(PartialEq)]
pub(super) struct Hint {
    pub label: SharedString,
    pub keys: Vec<String>,
}

pub(super) struct Panel {
    pub mode: PanelMode,
    bar: WeakEntity<Hud>,
    colors: Colors,
    list: Entity<ListPopoverList>,
    language_focus: [FocusHandle; 2],
    translation_focus: FocusHandle,
    translation: SharedString,
    pub(super) hint: Option<Hint>,
    closing_picker: Option<PanelMode>,
    tip_presence: PresenceState,
    picker_presence: PresenceState,
}

impl Panel {
    pub(super) fn new(
        bar: WeakEntity<Hud>,
        colors: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = cx.new(|cx| {
            let mut list =
                ListPopoverList::new(mumo_ui::ui_text!("shell.hud.model"), true, window, cx);
            list.set_width(native::MENU_WIDTH);
            list.set_fixed_list_height(Some(220.));
            list.set_hide_search_when_empty(true);
            list.set_empty_label(mumo_ui::ui_text!("shell.hud.models_empty"));
            list
        });
        cx.subscribe_in(
            &list,
            window,
            |this, _, event: &ListPopoverSelected, window, cx| match (this.mode, event) {
                (PanelMode::ModelPicker, ListPopoverSelected::Item(id)) => {
                    this.hide_picker(window, cx);
                    let id = id.clone();
                    let _ = this.bar.update(cx, |bar, cx| bar.select_model(id, cx));
                }
                (PanelMode::LanguageList(side), ListPopoverSelected::Item(id)) => {
                    let id = id.clone();
                    let _ = this
                        .bar
                        .update(cx, |bar, cx| bar.select_language(side, id, cx));
                    this.return_to_language_pair(side, window, cx);
                }
                (PanelMode::LanguageList(side), ListPopoverSelected::Footer) => {
                    this.return_to_language_pair(side, window, cx);
                }
                _ => {}
            },
        )
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if this.mode.picker().is_some() && !window.is_window_active() {
                this.hide_picker(window, cx);
            }
        })
        .detach();
        Self {
            bar,
            colors,
            list,
            language_focus: [cx.focus_handle(), cx.focus_handle()],
            translation_focus: cx.focus_handle(),
            translation: SharedString::default(),
            mode: PanelMode::Hidden,
            hint: None,
            closing_picker: None,
            tip_presence: PresenceState::new(false),
            picker_presence: PresenceState::new(false),
        }
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        if let PanelMode::LanguagePair(side) = self.mode {
            window.focus(&self.language_focus[side as usize], cx);
        } else if self.mode == PanelMode::Translation {
            window.focus(&self.translation_focus, cx);
        } else if let Some(focus) = self.list.read(cx).focus_handle(cx) {
            window.focus(&focus, cx);
        }
    }

    pub(super) fn hide(&mut self, cx: &mut Context<Self>) {
        self.mode = PanelMode::Hidden;
        self.translation = SharedString::default();
        self.hint = None;
        self.closing_picker = None;
        self.tip_presence = PresenceState::new(false);
        self.picker_presence = PresenceState::new(false);
        cx.notify();
    }

    pub(super) fn close_tip(&mut self, cx: &mut Context<Self>) {
        if self.mode == PanelMode::Tip {
            self.mode = PanelMode::Hidden;
            cx.notify();
        }
    }

    pub(super) fn show_tip(&mut self, hint: Hint, cx: &mut Context<Self>) {
        self.mode = PanelMode::Tip;
        self.closing_picker = None;
        self.picker_presence = PresenceState::new(false);
        self.hint = Some(hint);
        cx.notify();
    }

    pub(super) fn show_picker(
        &mut self,
        command: Command,
        state: &SnapshotHudState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> f32 {
        self.hint = None;
        self.closing_picker = None;
        self.tip_presence = PresenceState::new(false);
        if command == Command::Translation {
            self.mode = PanelMode::Translation;
            self.sync_translation(&state.translated_text, cx);
            return TRANSLATION_HEIGHT;
        }
        if command == Command::Languages {
            self.mode = PanelMode::LanguagePair(LanguageSide::Source);
            cx.notify();
            return LANGUAGE_PAIR_HEIGHT;
        }
        self.mode = PanelMode::ModelPicker;
        let items = state
            .available_models
            .iter()
            .map(|model| {
                let mut item =
                    PopoverItem::new(&model.ref_id, &model.name).with_group(&model.provider_name);
                item.keywords = format!("{} {}", model.provider_name, model.ref_id);
                item
            })
            .collect();
        let palette = (self.colors)(cx);
        self.list.update(cx, |list, cx| {
            list.set_search_title(mumo_ui::ui_text!("shell.hud.model"), window, cx);
            list.set_empty_label(mumo_ui::ui_text!("shell.hud.models_empty"));
            list.sync(items, state.active_model_ref.clone(), None, palette, cx);
            list.reset_search(window, cx);
        });
        cx.notify();
        f32::from(self.list.read(cx).preferred_height())
    }

    pub(super) fn sync_translation(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.mode == PanelMode::Translation {
            self.translation = text.to_owned().into();
            cx.notify();
        }
    }

    fn open_language_list(
        &mut self,
        side: LanguageSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = self.bar.upgrade() else {
            return;
        };
        let selected = side.name(&bar.read(cx).state).to_owned();
        let items = std::iter::once(&AUTOMATIC)
            .filter(|_| side == LanguageSide::Source)
            .chain(LANGUAGES)
            .map(|lang| {
                let mut item =
                    PopoverItem::new(lang.name, mumo_ui::i18n::language_display_name(lang));
                item.keywords = mumo_ui::i18n::language_search_keywords(lang);
                if let Some(flag) = lang.flag {
                    item.with_flag(flag)
                } else {
                    item.with_leading(PopoverLeading::Icon(PhosphorIconLead(I::Sparkle)))
                }
            })
            .collect();
        let palette = (self.colors)(cx);
        self.mode = PanelMode::LanguageList(side);
        self.list.update(cx, |list, cx| {
            list.set_search_title(side.label(), window, cx);
            list.set_empty_label(mumo_ui::ui_text!("common.no_results"));
            list.set_footer_icon(Some(I::ArrowLeft));
            list.sync(
                items,
                Some(selected),
                Some(mumo_ui::ui_text!("common.back").into()),
                palette,
                cx,
            );
            list.reset_search(window, cx);
        });
        self.resize_language_popup(f32::from(self.list.read(cx).preferred_height()), window, cx);
    }

    fn return_to_language_pair(
        &mut self,
        side: LanguageSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mode = PanelMode::LanguagePair(side);
        self.resize_language_popup(LANGUAGE_PAIR_HEIGHT, window, cx);
    }

    fn resize_language_popup(&mut self, height: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some((bar, anchor)) = self.bar.upgrade().and_then(|entity| {
            let bar = entity.read(cx);
            let anchor = bar.anchors.borrow()[Command::Languages as usize];
            anchor.map(|anchor| (bar.native, anchor))
        }) else {
            return;
        };
        if let Some(popup) = hwnd(window)
            && let Err(err) = native::present_popup(
                popup,
                bar,
                anchor,
                (native::MENU_WIDTH, height),
                native::PopupKind::Menu,
                true,
            )
        {
            eprintln!("Could not resize the capture language picker: {err}");
            self.hide_picker(window, cx);
            return;
        }
        // WM_SIZE cannot update the GPUI window while this event handler already holds it.
        window.bounds_changed(cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn language_pair(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = (self.colors)(cx);
        let bar = self.bar.upgrade();
        div()
            .w_full()
            .h(px(LANGUAGE_PAIR_HEIGHT))
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(6.))
            .rounded(px(22.))
            .border_1()
            .border_color(rgba_alpha(palette.border, 0.75))
            .bg(rgb(palette.popover.rgb()))
            .text_color(rgb(palette.popover_foreground.rgb()))
            .children([LanguageSide::Source, LanguageSide::Target].map(|side| {
                let name: SharedString = bar
                    .as_ref()
                    .map_or("", |bar| {
                        mumo_ui::i18n::language_label_by_name(side.name(&bar.read(cx).state))
                    })
                    .to_owned()
                    .into();
                mumo_button(
                    ("capture-language-side", side as usize),
                    ButtonVariant::Ghost,
                    ButtonSize::Default,
                    &palette,
                )
                .track_focus(&self.language_focus[side as usize])
                .accessibility_label(format!("{} {}", side.label(), name))
                .h(px(44.))
                .justify_start()
                .child(
                    div()
                        .text_role(TextRole::Control)
                        .flex_shrink_0()
                        .child(side.label()),
                )
                .child(
                    div()
                        .text_role(TextRole::Control)
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_right()
                        .text_color(rgb(palette.muted_foreground.rgb()))
                        .child(name),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(palette.muted_foreground.rgb()))
                        .child(icon(I::CaretRight, 14.)),
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.open_language_list(side, window, cx)
                    }),
                )
            }))
    }

    fn hide_after_frame(&self, window: &Window, cx: &Context<Self>) {
        let panel = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            if panel
                .upgrade()
                .is_some_and(|panel| panel.read(cx).mode == PanelMode::Hidden)
                && let Some(hwnd) = hwnd(window)
            {
                native::visibility(hwnd, false);
            }
        });
    }

    fn hide_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode.picker().is_none() {
            return;
        }
        self.closing_picker = Some(self.mode);
        self.mode = PanelMode::Hidden;
        if let Some(hwnd) = hwnd(window) {
            native::popup_interactive(hwnd, false);
            if !self.picker_presence.is_mounted() {
                native::visibility(hwnd, false);
            }
        }
        let _ = self.bar.update(cx, |bar, cx| {
            snapshot::set_hud_expanded(&bar.snapshot, false);
            cx.notify();
        });
        cx.notify();
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let surface = hwnd(window)
            .and_then(native::client_size)
            .unwrap_or(window.viewport_size());
        let reduce_motion = cx.reduce_motion();
        let picker_open = self.mode.picker().is_some();
        let had_picker = self.picker_presence.is_mounted();
        let (picker_progress, picker_running) = self.picker_presence.sample_open(
            picker_open,
            Instant::now(),
            if reduce_motion {
                (PICKER_REDUCED, PICKER_REDUCED)
            } else {
                (PICKER_IN, PICKER_OUT)
            },
            false,
        );
        if picker_running {
            window.request_animation_frame();
        }
        if self.picker_presence.is_mounted() {
            let shift = if reduce_motion {
                0.
            } else {
                -4. * (1. - picker_progress)
            };
            let content = match self.closing_picker.unwrap_or(self.mode) {
                PanelMode::LanguagePair(_) => self.language_pair(cx).into_any_element(),
                PanelMode::Translation => {
                    let p = (self.colors)(cx);
                    div()
                        .text_role(TextRole::Body)
                        .id("capture-full-translation")
                        .track_focus(&self.translation_focus)
                        .w_full()
                        .h(surface.height - px(4.))
                        .overflow_y_scroll()
                        .p(px(14.))
                        .rounded(px(18.))
                        .border_1()
                        .border_color(rgba_alpha(p.border, 0.75))
                        .bg(rgb(p.popover.rgb()))
                        .text_color(rgb(p.popover_foreground.rgb()))
                        .child(self.translation.clone())
                        .into_any_element()
                }
                _ => self.list.clone().into_any_element(),
            };
            return div()
                .text_role(TextRole::UiBody)
                .w(surface.width)
                .h(surface.height)
                .font(ui_font())
                .opacity(picker_progress)
                .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        if let PanelMode::LanguageList(side) = this.mode {
                            this.return_to_language_pair(side, window, cx);
                        } else {
                            this.hide_picker(window, cx);
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .child(div().relative().top(px(shift)).child(content))
                .into_any_element();
        }
        if had_picker {
            self.closing_picker = None;
            self.hide_after_frame(window, cx);
        }

        let (progress, running) = self.tip_presence.sample_open(
            self.mode == PanelMode::Tip,
            Instant::now(),
            (if reduce_motion { TIP_REDUCED } else { TIP_IN }, TIP_OUT),
            false,
        );
        if running {
            window.request_animation_frame();
        }
        if !self.tip_presence.is_mounted() {
            if self.hint.take().is_some() {
                self.hide_after_frame(window, cx);
            }
            return div().into_any_element();
        }
        let Some(hint) = &self.hint else {
            return div().into_any_element();
        };
        let p = (self.colors)(cx);
        let motion = if reduce_motion { 1. } else { progress };
        let shift = 2. * (1. - motion);
        let scale = mix(0.97, 1., motion);
        let inset = f32::from(surface.width) * (1. - scale) * 0.5;
        div()
            .w(surface.width)
            .h(surface.height)
            .relative()
            .child(
                TextRole::Tooltip
                    .apply_scaled(div(), scale)
                    .absolute()
                    .inset_0()
                    .left(px(inset))
                    .right(px(inset))
                    .bottom(px(2. + shift))
                    .top(px(2. - shift))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .pl(px(12. * scale))
                    .pr(px(if hint.keys.is_empty() { 12. } else { 6. } * scale))
                    .rounded(px(18. * scale))
                    .opacity(progress)
                    .bg(rgb(p.foreground.rgb()))
                    .text_color(rgb(p.background.rgb()))
                    .font(ui_font())
                    .child(div().min_w_0().truncate().child(hint.label.clone()))
                    .when(!hint.keys.is_empty(), |body| {
                        body.child(keycaps(hint.keys.iter().map(String::as_str), true, &p))
                    }),
            )
            .into_any_element()
    }
}
