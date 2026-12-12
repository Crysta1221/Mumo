mod attachments;
mod mode_switch;
mod pickers;

use crate::components::SmoothScrollExt;
use mode_switch::lab_color;

use std::{
    f32::consts::PI,
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window,
    base::{
        Scrollbar,
        input::{InputEvent, Textarea, TextareaState},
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
        PopoverLeading, mumo_button, mumo_icon_button, reveal, with_tooltip, with_tooltip_shortcut,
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
            Self::Source => ui_text!("composer.translation"),
            Self::Target => ui_text!("composer.translation_2"),
            Self::Style => ui_text!("common.writing_style"),
            Self::Model => ui_text!("composer.model"),
            Self::LearnKind => ui_text!("composer.kind"),
            Self::LearnLevel => ui_text!("composer.level"),
        }
    }

    fn title_for_mode(self, mode: Mode) -> &'static str {
        match (self, mode) {
            (Self::Source, Mode::Translate) => ui_text!("composer.translation"),
            (Self::Source, _) => ui_text!("composer.title_for_mode.input_language"),
            (Self::Target, Mode::Translate) => ui_text!("composer.translation_2"),
            (Self::Target, Mode::Talk) => ui_text!("composer.title_for_mode.language"),
            (Self::Target, Mode::Learn) => ui_text!("composer.title_for_mode.language_2"),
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

#[derive(Clone, Debug)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub keywords: String,
    pub leading: Option<PopoverLeading>,
    pub group: Option<String>,
    pub badge: Option<String>,
}

impl Choice {
    pub fn simple(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            keywords: String::new(),
            leading: None,
            group: None,
            badge: None,
        }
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
            TextareaState::new(window, cx)
                .placeholder(prompt_for(&display))
                .submit_on_enter(display.submit_on_enter)
                .auto_grow(1, 14)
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
                        InputEvent::PressEnter { .. } if !draft.read(cx).is_composing() => {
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
                move |_, _, event: &ListPopoverSelected, _, cx| match event {
                    ListPopoverSelected::Item(id) => {
                        cx.emit(ComposerEvent::Choose(kind, id.clone()))
                    }
                    ListPopoverSelected::Footer => match kind {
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
        self.display = display;
        self.sync_pickers(cx);
        cx.notify();
    }

    fn sync_pickers(&self, cx: &mut Context<Self>) {
        let palette = self.display.palette;
        for (i, kind) in PickerKind::ALL.into_iter().enumerate() {
            let is_model = kind == PickerKind::Model;
            let items: Vec<PopoverItem> = self.display.choices[i]
                .iter()
                .map(|c| {
                    let translation_only =
                        c.badge.as_deref() == Some(ui_text!("common.translation_only"));
                    let label = if is_model && translation_only {
                        ui_fmt!("composer.sync_pickers.translation", c.label)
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
                    if !is_model && let Some(badge) = &c.badge {
                        item = item.with_badge(badge);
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
                PickerKind::Model => (
                    Some(ui_text!("composer.sync_pickers.model").to_owned()),
                    Some(I::Gear),
                    true,
                    Some(256.0),
                    ui_text!("composer.sync_pickers.model_2"),
                ),
                PickerKind::Style if self.display.style_manage_footer => (
                    Some(ui_text!("composer.sync_pickers.style").to_owned()),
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

    pub fn attachment_support(&self) -> (bool, bool) {
        (
            self.display.can_attach_image && !self.display.reading_attachment,
            self.display.can_attach_pdf && !self.display.reading_attachment,
        )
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

    fn quote_row(&self, cx: &Context<Self>) -> AnyElement {
        let palette = &self.display.palette;
        let shown = self
            .display
            .quote_text
            .as_deref()
            .unwrap_or(&self.last_quote_preview)
            .to_owned();
        let row = div().pb(px(8.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(4.))
                .pr(px(4.))
                .pl(px(14.))
                .rounded(px(18.))
                .bg(rgba_alpha(palette.secondary, 0.70))
                .text_size(px(13.))
                .text_color(rgb(palette.muted_foreground.rgb()))
                .child(icon(I::ArrowBendUpLeft, 16.))
                .child(with_tooltip(
                    div()
                        .id("composer-quote-text")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(shown.clone())),
                    "composer-quote-tip",
                    shown,
                    palette,
                ))
                .child(with_tooltip(
                    mumo_icon_button(
                        "clear-quote",
                        I::X,
                        ui_text!("composer.quote_row.label"),
                        ButtonSize::IconSm,
                        palette,
                    )
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::ClearQuote))),
                    "clear-quote-tip",
                    ui_text!("composer.quote_row.label"),
                    palette,
                )),
        );
        reveal(
            "composer-quote-reveal",
            self.display.quote_text.is_some(),
            row,
        )
        .timing(PresenceTiming::new(200, EASE_OUT))
        .into_any_element()
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = &self.display.palette;
        let can_send = self.can_send(cx);
        let file = self.display.attachment.clone();
        let is_pdf =
            self.display.mode == Mode::Translate && file.as_ref().is_some_and(|(_, pdf)| *pdf);
        let show_pickers = !self.display.quote_hidden_pickers;
        let weak = cx.weak_entity();
        let mode_settings_label =
            ui_fmt!("composer.render.settings", mode_label(self.display.mode));
        let max_editor_h = f32::from(window.viewport_size().height) * 0.40;

        let attach_btn = self.attach_control(cx);

        let settings_btn = with_tooltip(
            mumo_icon_button(
                "mode-settings",
                I::SlidersHorizontal,
                mode_settings_label.clone(),
                ButtonSize::Icon,
                palette,
            )
            .text_color(rgb(palette.muted_foreground.rgb()))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(ComposerEvent::Settings);
                cx.stop_propagation();
            })),
            "mode-settings-tip",
            mode_settings_label,
            palette,
        );

        let send_label = if is_pdf {
            ui_text!("composer.render.translation")
        } else if self.display.mode == Mode::Translate {
            ui_text!("common.translate")
        } else {
            ui_text!("composer.render.send")
        };
        let send_hover: gpui_kit::Hsla = rgb(palette.primary_hover.rgb()).into();
        let send_actionable = can_send
            || (!self.display.busy
                && !self.display.reading_attachment
                && self.display.setup_state != ComposerSetupState::Ready
                && self.has_sendable_content(cx));
        let send_btn = gpui_kit::base::Button::new("submit")
            .h(px(40.))
            .min_w(px(40.))
            .when(is_pdf, |b| b.px(px(12.)).font_weight(FontWeight::MEDIUM))
            .text_size(px(14.))
            .flex()
            .justify_center()
            .items_center()
            .rounded_full()
            .flex_shrink_0()
            .accessibility_label(send_label)
            .bg(rgb(palette.primary.rgb()))
            .text_color(rgb(palette.primary_foreground.rgb()))
            .disabled(!send_actionable)
            .when(!can_send, |b| b.opacity(0.50))
            .when(send_actionable, |b| {
                b.cursor_pointer().hover(move |s| s.bg(send_hover))
            })
            .when_else(
                is_pdf,
                |b| b.child(ui_text!("composer.render.translation")),
                |b| b.child(icon(I::ArrowUp, 16.)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.send(cx);
                cx.stop_propagation();
            }));

        let submit_el: AnyElement = if self.display.adjustment_blocked {
            with_tooltip(
                div().id("send-blocked-wrap").child(send_btn),
                "send-blocked-tip",
                ui_text!("composer.render.translation_model_error"),
                palette,
            )
            .into_any_element()
        } else if self.display.setup_state != ComposerSetupState::Ready {
            let tip = match &self.display.setup_state {
                ComposerSetupState::NoProvider => ui_text!("composer.setup.no_provider_tip"),
                ComposerSetupState::ModelUnselected => ui_text!("composer.setup.choose_model_tip"),
                ComposerSetupState::ReauthRequired { .. } => ui_text!("composer.setup.reauth_tip"),
                ComposerSetupState::ModeNeedsCompatibleModel => {
                    ui_text!("composer.setup.add_compatible_model")
                }
                ComposerSetupState::Ready => send_label,
            };
            with_tooltip(
                div().id("send-setup-wrap").child(send_btn),
                "send-setup-tip",
                tip,
                palette,
            )
            .into_any_element()
        } else if self.display.submit_on_enter {
            with_tooltip_shortcut(
                div().id("send-enter-wrap").child(send_btn),
                "send-enter-tip",
                send_label,
                &["Enter"],
                palette,
            )
            .into_any_element()
        } else {
            with_tooltip_shortcut(
                div().id("send-ctrl-wrap").child(send_btn),
                "send-ctrl-tip",
                send_label,
                &["Ctrl", "Enter"],
                palette,
            )
            .into_any_element()
        };

        let model_control: AnyElement = match &self.display.setup_state {
            ComposerSetupState::NoProvider => mumo_button(
                "composer-setup-add-provider",
                ButtonVariant::Default,
                ButtonSize::Sm,
                palette,
            )
            .h(px(36.))
            .px(px(14.))
            .child(icon(I::Plug, 15.))
            .child(ui_text!("composer.setup.add_provider"))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(ComposerEvent::AddProvider);
                cx.stop_propagation();
            }))
            .into_any_element(),
            ComposerSetupState::ModelUnselected => {
                if self.display.choices[PickerKind::Model as usize].is_empty() {
                    mumo_button(
                        "composer-setup-choose-model",
                        ButtonVariant::Default,
                        ButtonSize::Sm,
                        palette,
                    )
                    .h(px(36.))
                    .px(px(14.))
                    .child(icon(I::SlidersHorizontal, 15.))
                    .child(ui_text!("composer.setup.choose_model"))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(ComposerEvent::Models);
                        cx.stop_propagation();
                    }))
                    .into_any_element()
                } else {
                    self.picker(PickerKind::Model, cx)
                }
            }
            ComposerSetupState::ReauthRequired { provider_id } => {
                let pid = provider_id.clone();
                with_tooltip(
                    mumo_button(
                        "composer-setup-reauth",
                        ButtonVariant::Default,
                        ButtonSize::Sm,
                        palette,
                    )
                    .h(px(36.))
                    .px(px(14.))
                    .child(icon(I::ArrowClockwise, 15.))
                    .child(ui_text!("composer.setup.reauth"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ComposerEvent::Reauth(pid.clone()));
                        cx.stop_propagation();
                    })),
                    "composer-setup-reauth-tip",
                    ui_text!("composer.setup.reauth_tip"),
                    palette,
                )
                .into_any_element()
            }
            ComposerSetupState::ModeNeedsCompatibleModel => mumo_button(
                "composer-setup-add-compatible",
                ButtonVariant::Outline,
                ButtonSize::Sm,
                palette,
            )
            .h(px(36.))
            .px(px(14.))
            .child(icon(I::Plug, 15.))
            .child(ui_text!("composer.setup.add_compatible_model"))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(ComposerEvent::AddProvider);
                cx.stop_propagation();
            }))
            .into_any_element(),
            ComposerSetupState::Ready => self.picker(PickerKind::Model, cx),
        };

        let usage_btn = self.display.active_is_chatgpt_oauth.then(|| {
            with_tooltip(
                mumo_icon_button(
                    "composer-chatgpt-usage",
                    I::ArrowSquareOut,
                    ui_text!("composer.setup.usage_link"),
                    ButtonSize::IconSm,
                    palette,
                )
                .text_color(rgb(palette.muted_foreground.rgb()))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(ComposerEvent::OpenChatGptUsage);
                    cx.stop_propagation();
                })),
                "composer-chatgpt-usage-tip",
                ui_text!("composer.setup.usage_link_tip"),
                palette,
            )
        });

        let controls = div()
            .id("composer-controls")
            .flex()
            .gap(px(4.))
            .items_center()
            .px(px(12.))
            .pb(px(12.))
            .pt(px(4.))
            .on_click(cx.listener(|this, _, window, cx| {
                this.focus(window, cx);
            }))
            .child(attach_btn)
            .child(settings_btn)
            .child(self.tabs(window, cx))
            .child(div().flex_1())
            .children(usage_btn)
            .child(model_control)
            .child(submit_el);

        let card = div()
            .relative()
            .flex()
            .flex_col()
            .rounded(px(28.))
            .border_1()
            .border_color(rgb(palette.input.rgb()))
            .bg(rgb(palette.content.rgb()))
            .when(show_pickers, |body| body.child(self.sheet_bar(window, cx)))
            .when_some(file, |body, (name, is_pdf_file)| {
                let dismiss_label = if is_pdf_file {
                    ui_text!("composer.render.attachment_file")
                } else {
                    ui_text!("composer.render.attachment_image")
                };
                body.child(
                    div()
                        .self_start()
                        .mx(px(20.))
                        .mt(px(12.))
                        .max_w(gpui_kit::relative(0.9))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(14.))
                        .bg(rgb(palette.muted.rgb()))
                        .py(px(4.))
                        .pr(px(4.))
                        .pl(px(12.))
                        .text_size(px(14.))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(palette.foreground.rgb()))
                                .child(icon(if is_pdf_file { I::FilePdf } else { I::Image }, 16.)),
                        )
                        .child(div().min_w_0().truncate().child(name))
                        .child(
                            mumo_icon_button(
                                "remove-attachment",
                                I::X,
                                dismiss_label,
                                ButtonSize::IconXs,
                                palette,
                            )
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(ComposerEvent::ClearAttachment);
                            })),
                        ),
                )
            })
            .when(!is_pdf, |body| {
                let scroll = self.draft_scroll.clone();
                body.child(
                    div()
                        .relative()
                        .w_full()
                        .max_h(px(max_editor_h))
                        .child(
                            div()
                                .id("composer-textarea-scroll")
                                .w_full()
                                .max_h(px(max_editor_h))
                                .overflow_y_scroll()
                                .smooth_scroll(&scroll)
                                .child(
                                    div()
                                        .w_full()
                                        .px(px(20.))
                                        .pt(px(16.))
                                        .pb(px(4.))
                                        .text_size(px(14.))
                                        .line_height(px(21.))
                                        .child(Textarea::new(&self.draft)),
                                ),
                        )
                        .child(Scrollbar::vertical(&scroll)),
                )
            })
            .child(controls);

        div()
            .id("composer-root")
            .relative()
            .w_full()
            .max_w(px(768.))
            .px(px(16.))
            .pb(px(16.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .capture_key_down(cx.listener(|_, key: &KeyDownEvent, window, cx| {
                if key.keystroke.key == "v"
                    && (key.keystroke.modifiers.control || key.keystroke.modifiers.platform)
                    && !key.keystroke.modifiers.alt
                    && !key.keystroke.modifiers.shift
                    && let Some(item) = cx.read_from_clipboard()
                {
                    let mut image = None;
                    let mut paths = None;
                    for entry in item.into_entries() {
                        match entry {
                            gpui_kit::ClipboardEntry::Image(img) if image.is_none() => {
                                image = Some(img);
                            }
                            gpui_kit::ClipboardEntry::ExternalPaths(ext) if paths.is_none() => {
                                paths = Some(ext);
                            }
                            _ => {}
                        }
                    }
                    if let Some(img) = image {
                        cx.emit(ComposerEvent::PasteClipboardImage(img));
                        window.prevent_default();
                        cx.stop_propagation();
                    } else if let Some(ext) = paths {
                        cx.emit(ComposerEvent::PasteClipboardPaths(ext));
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }
            }))
            .on_key_down(cx.listener(move |this, key: &KeyDownEvent, window, cx| {
                if is_pdf
                    && key.keystroke.modifiers.control
                    && !key.keystroke.modifiers.alt
                    && !key.keystroke.modifiers.shift
                    && key.keystroke.key == "enter"
                {
                    this.send(cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(self.quote_row(cx))
            .child(card)
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let next_narrow = f32::from(bounds.size.width) - 32. <= NARROW_COL_PX;
                        let _ = weak.update(cx, |this, cx| {
                            if this.narrow != next_narrow {
                                this.narrow = next_narrow;
                                cx.notify();
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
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
        ui_text!("composer.prompt_for.label")
    } else if display.quote_text.is_some() {
        ui_text!("composer.prompt_for.label_2")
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
mod tests {
    use super::*;

    #[test]
    fn starter_chips_hide_while_draft_has_text() {
        assert!(should_show_starters(""));
        assert!(should_show_starters("   \n\t "));
        assert!(!should_show_starters("Hello"));
        assert!(!should_show_starters("翻訳したい文章"));
    }
}
