mod chat_input;
mod view;

pub(crate) use chat_input::{chat_draft, chat_editor, composer_card, send_button, send_shortcut, submit_key};

pub(crate) const MAX_WIDTH: f32 = 768.;
pub(crate) const GUTTER: f32 = 16.;
pub(crate) const TEXT_INSET: f32 = 20.;

mod attachments;
mod mode_switch;
mod pickers;

use mode_switch::lab_color;

use std::{
    f32::consts::PI,
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window,
    base::{
        input::{InputEvent, TextareaState},
    },
    canvas, div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    storage::Mode,
    theme::{ColorScheme, ThemePalette, mode_palette},
};

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, ListPopoverList, ListPopoverSelected, PopoverItem,
        PopoverLeading, mumo_button, mumo_icon_button, reveal, with_tooltip,
    },
    motion::{EASE, EASE_OUT, EASE_SWAP_ROTATE, PresenceTiming, Transition, rgba_alpha},
};

const TAB_SPACING: f32 = 2.0;
const TAB_PADDING: f32 = 3.0;
const NARROW_TAB: f32 = 34.0;
const TAB_DURATION: Duration = Duration::from_millis(400);
const TAB_COLOR_DURATION: Duration = Duration::from_millis(250);
const SWAP_ROTATE_DURATION: Duration = Duration::from_millis(350);
const NARROW_COL_PX: f32 = 544.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKind {
    Source,
    Target,
    Style,
    Model,
    LearnKind,
    LearnLevel,
}

impl PickerKind {
    const ALL: [Self; 6] = [
        Self::Source,
        Self::Target,
        Self::Style,
        Self::Model,
        Self::LearnKind,
        Self::LearnLevel,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Source => ui_text!("composer.languages.source"),
            Self::Target => ui_text!("composer.languages.target"),
            Self::Style => ui_text!("common.writing_style"),
            Self::Model => ui_text!("composer.model"),
            Self::LearnKind => ui_text!("composer.kind"),
            Self::LearnLevel => ui_text!("composer.level"),
        }
    }

    fn title_for_mode(self, mode: Mode) -> &'static str {
        match (self, mode) {
            (Self::Source, Mode::Translate) => ui_text!("composer.languages.source"),
            (Self::Source, _) => ui_text!("composer.languages.input"),
            (Self::Target, Mode::Translate) => ui_text!("composer.languages.target"),
            (Self::Target, Mode::Talk) => ui_text!("composer.languages.target_title"),
            (Self::Target, Mode::Learn) => ui_text!("composer.languages.study"),
            _ => self.title(),
        }
    }

    fn search_title(self) -> &'static str {
        match self {
            Self::Source | Self::Target => ui_text!("composer.search_title.language"),
            Self::Model => ui_text!("composer.search_title.model"),
            _ => self.title(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub keywords: String,
    pub leading: Option<PopoverLeading>,
    pub group: Option<String>,
    pub translation_only: bool,
}

impl Choice {
    pub fn simple(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            keywords: String::new(),
            leading: None,
            group: None,
            translation_only: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AttachmentSupport {
    pub image: bool,
    pub pdf: bool,
}

impl AttachmentSupport {
    pub const NONE: Self = Self {
        image: false,
        pdf: false,
    };

    pub fn any(self) -> bool {
        self.image || self.pdf
    }
}

/// Setup readiness state for the active workspace mode.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum ComposerSetupState {
    #[default]
    Ready,
    /// No provider is connected / no models are available at all.
    NoProvider,
    /// At least one provider/model exists, but no model is selected for the active mode.
    ModelUnselected,
    /// An OAuth provider (e.g. ChatGPT) requires re-authentication.
    ReauthRequired { provider_id: String },
    /// Talk or Learn mode is active while only translation-only models are available.
    ModeNeedsCompatibleModel,
}

#[derive(Clone)]
pub struct ComposerDisplay {
    pub mode: Mode,
    pub scheme: ColorScheme,
    pub palette: ThemePalette,
    pub labels: [String; 6],
    pub selected_ids: [Option<String>; 6],
    pub choices: [Vec<Choice>; 6],
    pub can_swap: bool,
    pub style_disabled_reason: Option<String>,
    pub style_manage_footer: bool,
    pub model_ready: bool,
    pub setup_state: ComposerSetupState,
    pub active_is_chatgpt_oauth: bool,
    pub model_tooltip: Option<String>,
    pub can_attach_image: bool,
    pub can_attach_pdf: bool,
    pub reading_attachment: bool,
    pub busy: bool,
    pub submit_on_enter: bool,
    pub quote_text: Option<String>,
    pub quote_hidden_pickers: bool,
    pub has_quote_change: bool,
    pub adjustment_blocked: bool,
    pub attachment: Option<(String, bool)>,
}

pub enum ComposerEvent {
    Send(String),
    /// Emitted when the user attempts to send while setup is incomplete (draft is preserved).
    SendBlocked(ComposerSetupState),
    Switch(Mode),
    Choose(PickerKind, String),
    Swap,
    Attach,
    PasteImage,
    /// Clipboard paste intercepted on the composer textarea containing an image or file path.
    PasteClipboardImage(gpui_kit::Image),
    PasteClipboardPaths(gpui_kit::ExternalPaths),
    ClearAttachment,
    ClearQuote,
    Settings,
    Providers,
    AddProvider,
    Models,
    Reauth(String),
    OpenChatGptUsage,
    Styles,
    DraftChanged,
}

pub struct Composer {
    draft: Entity<TextareaState>,
    draft_scroll: ScrollHandle,
    pickers: [Entity<ListPopoverList>; 6],
    locale: &'static str,
    narrow: bool,
    pair_src_w: f32,
    pair_tgt_w: f32,
    display: ComposerDisplay,
    tab_color: Transition<3>,
    swap_turns: usize,
    swap_angle: Transition<1>,
    last_quote_preview: String,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ComposerEvent> for Composer {}

impl Composer {
    pub fn new(display: ComposerDisplay, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let draft = cx.new(|cx| {
            chat_draft(prompt_for(&display), display.submit_on_enter, window, cx)
        });
        let pickers = PickerKind::ALL.map(|kind| {
            let searchable = matches!(
                kind,
                PickerKind::Source | PickerKind::Target | PickerKind::Model
            );
            cx.new(|cx| ListPopoverList::new(kind.search_title(), searchable, window, cx))
        });

        let mut subscriptions =
            vec![
                cx.subscribe_in(
                    &draft,
                    window,
                    |this, draft, event: &InputEvent, _, cx| match event {
                        InputEvent::Change => {
                            cx.emit(ComposerEvent::DraftChanged);
                            cx.notify();
                        }
                        InputEvent::PressEnter { secondary, shift }
                            if submit_key(this.display.submit_on_enter, *secondary, *shift)
                                && !draft.read(cx).is_composing() =>
                        {
                            this.send(cx)
                        }
                        _ => {}
                    },
                ),
            ];
        for (index, picker) in pickers.iter().enumerate() {
            let kind = PickerKind::ALL[index];
            subscriptions.push(cx.subscribe_in(
                picker,
                window,
                move |this, _, event: &ListPopoverSelected, _, cx| match event {
                    ListPopoverSelected::Item(id) => {
                        cx.emit(ComposerEvent::Choose(kind, id.clone()))
                    }
                    ListPopoverSelected::Footer => match kind {
                        PickerKind::Model
                            if this.display.setup_state == ComposerSetupState::NoProvider =>
                        {
                            cx.emit(ComposerEvent::AddProvider)
                        }
                        PickerKind::Model => cx.emit(ComposerEvent::Providers),
                        PickerKind::Style => cx.emit(ComposerEvent::Styles),
                        _ => {}
                    },
                },
            ));
        }

        let tab_color = Transition::new(lab_color(
            mode_palette(display.mode, display.scheme).primary,
        ));
        let last_quote_preview = display.quote_text.clone().unwrap_or_default();

        let this = Self {
            draft,
            draft_scroll: ScrollHandle::new(),
            pickers,
            locale: crate::i18n::current_locale_id(),
            narrow: false,
            pair_src_w: 136.0,
            pair_tgt_w: 136.0,
            display: display.clone(),
            tab_color,
            swap_turns: 0,
            swap_angle: Transition::new([0.0]),
            last_quote_preview,
            _subscriptions: subscriptions,
        };
        this.sync_pickers(cx);
        this
    }

    pub fn update_display(
        &mut self,
        display: ComposerDisplay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = Instant::now();
        self.tab_color.retarget(
            lab_color(mode_palette(display.mode, display.scheme).primary),
            now,
            TAB_COLOR_DURATION,
            EASE,
        );
        let current_locale = crate::i18n::current_locale_id();
        let locale_changed = self.locale != current_locale;
        if locale_changed {
            self.locale = current_locale;
            for (i, kind) in PickerKind::ALL.into_iter().enumerate() {
                self.pickers[i].update(cx, |picker, cx| {
                    picker.set_search_title(kind.search_title(), window, cx);
                    picker.set_empty_label(ui_text!("common.no_results"));
                });
            }
        }
        if locale_changed
            || display.mode != self.display.mode
            || display.submit_on_enter != self.display.submit_on_enter
            || display.quote_text.is_some() != self.display.quote_text.is_some()
            || display.quote_hidden_pickers != self.display.quote_hidden_pickers
        {
            let prompt = prompt_for(&display);
            let submit_on_enter = display.submit_on_enter;
            self.draft.update(cx, |draft, cx| {
                draft.set_accessibility(
                    gpui_kit::base::input::InputAccessibility::new(Some(
                        gpui_kit::Role::MultilineTextInput,
                    ))
                    .with_label(Some(prompt.into())),
                );
                draft.set_placeholder(prompt, window, cx);
                draft.set_submit_on_enter(submit_on_enter, cx);
            });
        }
        if display.labels[PickerKind::Source as usize]
            != self.display.labels[PickerKind::Source as usize]
            || display.labels[PickerKind::Target as usize]
                != self.display.labels[PickerKind::Target as usize]
        {
            self.pair_src_w = 136.0;
            self.pair_tgt_w = 136.0;
        }
        if let Some(q) = &display.quote_text {
            self.last_quote_preview = q.clone();
        }
        let pickers_changed = locale_changed
            || display.setup_state != self.display.setup_state
            || display.choices != self.display.choices
            || display.labels != self.display.labels
            || display.selected_ids != self.display.selected_ids
            || display.style_manage_footer != self.display.style_manage_footer
            || display.palette != self.display.palette;
        self.display = display;
        if pickers_changed {
            self.sync_pickers(cx);
        }
        cx.notify();
    }

    fn sync_pickers(&self, cx: &mut Context<Self>) {
        let palette = self.display.palette;
        for (i, kind) in PickerKind::ALL.into_iter().enumerate() {
            let is_model = kind == PickerKind::Model;
            let items: Vec<PopoverItem> = self.display.choices[i]
                .iter()
                .map(|c| {
                    let label = if is_model && c.translation_only {
                        ui_fmt!("composer.model_picker.translation_only", c.label)
                    } else {
                        c.label.clone()
                    };
                    let mut item = PopoverItem::new(&c.id, label);
                    item.keywords = c.keywords.clone();
                    if !is_model && let Some(leading) = &c.leading {
                        item = item.with_leading(leading.clone());
                    }
                    if let Some(group) = &c.group {
                        item = item.with_group(group);
                    }
                    item
                })
                .collect();
            let selected = self.display.selected_ids[i].clone().or_else(|| {
                let target_label = &self.display.labels[i];
                self.display.choices[i]
                    .iter()
                    .find(|c| &c.label == target_label || &c.id == target_label)
                    .map(|c| c.id.clone())
            });
            let (footer, footer_icon, hide_empty_search, fixed_height, empty_label) = match kind {
                PickerKind::Model if self.display.setup_state == ComposerSetupState::NoProvider => {
                    (
                        Some(ui_text!("composer.setup.add_provider").to_owned()),
                        Some(I::Plug),
                        true,
                        None,
                        ui_text!("composer.model_picker.empty"),
                    )
                }
                PickerKind::Model => (
                    Some(ui_text!("composer.model_picker.manage").to_owned()),
                    Some(I::Gear),
                    true,
                    Some(256.0),
                    ui_text!("composer.model_picker.empty"),
                ),
                PickerKind::Style if self.display.style_manage_footer => (
                    Some(ui_text!("composer.style_picker.manage").to_owned()),
                    Some(I::Gear),
                    false,
                    None,
                    ui_text!("common.no_results"),
                ),
                _ => (None, None, false, None, ui_text!("common.no_results")),
            };
            self.pickers[i].update(cx, |list, cx| {
                list.set_hide_search_when_empty(hide_empty_search);
                list.set_fixed_list_height(fixed_height);
                list.set_empty_label(empty_label);
                list.set_footer_icon(footer_icon);
                list.sync(items, selected, footer, palette, cx);
            });
        }
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.update(cx, |draft, cx| draft.focus(window, cx));
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft
            .update(cx, |draft, cx| draft.set_value("", window, cx));
        self.focus(window, cx);
    }

    /// Keep a draft typed between rendering a suggestion and clicking it.
    pub fn insert(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        if should_show_starters(&self.draft.read(cx).value()) {
            self.insert_at_cursor(value, window, cx);
        }
    }

    /// GPUI replaces the current selection, or inserts at the caret when it is empty.
    pub fn insert_at_cursor(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.update(cx, |draft, cx| {
            draft.replace(value, window, cx);
        });
        self.focus(window, cx);
        cx.emit(ComposerEvent::DraftChanged);
        cx.notify();
    }

    pub fn is_composing(&self, cx: &gpui_kit::App) -> bool {
        self.draft.read(cx).is_composing()
    }

    pub fn draft_value(&self, cx: &gpui_kit::App) -> String {
        self.draft.read(cx).value().to_string()
    }

    pub fn rotate_swap(&mut self, cx: &mut Context<Self>) {
        if !self.display.can_swap {
            return;
        }
        self.swap_turns = self.swap_turns.saturating_add(1);
        let target_rad = self.swap_turns as f32 * PI;
        self.swap_angle.retarget(
            [target_rad],
            Instant::now(),
            SWAP_ROTATE_DURATION,
            EASE_SWAP_ROTATE,
        );
        cx.notify();
    }

    fn has_sendable_content(&self, cx: &gpui_kit::App) -> bool {
        self.display.attachment.is_some()
            || self.display.has_quote_change
            || !self.draft.read(cx).value().trim().is_empty()
    }

    fn can_send(&self, cx: &gpui_kit::App) -> bool {
        self.display.model_ready
            && self.display.setup_state == ComposerSetupState::Ready
            && !self.display.busy
            && !self.display.reading_attachment
            && !self.display.adjustment_blocked
            && self.has_sendable_content(cx)
    }

    fn send(&self, cx: &mut Context<Self>) {
        if self.can_send(cx) {
            cx.emit(ComposerEvent::Send(
                self.draft.read(cx).value().trim().to_owned(),
            ));
        } else if !self.display.busy
            && !self.display.reading_attachment
            && self.display.setup_state != ComposerSetupState::Ready
            && self.has_sendable_content(cx)
        {
            // Never silently ignore Enter/Send or clear the draft when setup is incomplete.
            cx.emit(ComposerEvent::SendBlocked(self.display.setup_state.clone()));
        }
    }

    fn trigger_swap(&mut self, cx: &mut Context<Self>) {
        if !self.display.can_swap {
            return;
        }
        self.rotate_swap(cx);
        cx.emit(ComposerEvent::Swap);
    }
}

pub fn mode_icon(mode: Mode) -> I {
    match mode {
        Mode::Translate => I::Translate,
        Mode::Talk => I::ChatCircleDots,
        Mode::Learn => I::GraduationCap,
    }
}

pub fn mode_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Translate => ui_text!("common.translate"),
        Mode::Talk => ui_text!("composer.mode_label.chat"),
        Mode::Learn => ui_text!("common.learn"),
    }
}

fn prompt_for(display: &ComposerDisplay) -> &'static str {
    if display.quote_hidden_pickers {
        ui_text!("composer.adjustment.ask_prompt")
    } else if display.quote_text.is_some() {
        ui_text!("composer.adjustment.edit_prompt")
    } else {
        placeholder(display.mode)
    }
}

fn placeholder(mode: Mode) -> &'static str {
    match mode {
        Mode::Translate => ui_text!("composer.placeholder.text_input"),
        Mode::Talk => ui_text!("composer.placeholder.text_question_input"),
        Mode::Learn => ui_text!("composer.placeholder.question_input"),
    }
}

pub(crate) fn should_show_starters(draft: &str) -> bool {
    draft.trim().is_empty()
}

#[cfg(test)]
mod tests;
