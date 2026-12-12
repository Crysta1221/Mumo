use crate::preferences;

use super::{ModelOverride, Workspace, dialog, mode_value};
use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{ButtonSize, ButtonVariant, PhosphorIconLead, PopoverLeading, mumo_button},
    composer::{Choice, Composer, ComposerDisplay, ComposerEvent, ComposerSetupState, PickerKind},
    settings::SettingsSection,
    turn_config::{self, Model},
};
use gpui_kit::{
    AnyElement, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Styled, Window, px, rgb,
};
use mumo_core::{
    byok::types::{AuthMode, CHATGPT_USAGE_SETTINGS_URL, ProviderKind},
    harness::types::QuoteInput,
    language::{AUTO_SOURCE, LANGUAGES},
    storage::{Mode, SettingsFile},
    style::{AUTO_STYLE, JAPANESE_FORMS, PRESET_STYLES, StyleMark, custom_styles},
    theme::{ColorScheme, ThemePalette},
};
use serde_json::json;
use std::collections::HashMap;

impl Workspace {
    pub(super) fn sync_snapshot(&self) {
        let Some(snapshot) = self.services.snapshot.clone() else {
            return;
        };
        let active = turn_config::snapshot_model(&self.settings, &self.models);
        let config = turn_config::snapshot_config(&self.settings, &self.models, active);
        self.services.runtime.spawn(async move {
            let _ = mumo_core::snapshot::snapshot_sync_config(snapshot, config).await;
        });
    }

    /// Checks OCR + translation model readiness BEFORE entering region selection,
    /// notifying the user of only the missing item(s) and guiding directly to the right settings page.
    pub(super) fn start_snapshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = self.services.snapshot.clone() else {
            return;
        };
        let has_model = turn_config::snapshot_model(&self.settings, &self.models).is_some();
        let ocr_task = self.services.runtime.spawn(async move {
            mumo_core::snapshot::models::snapshot_ocr_status(&snapshot).await
        });
        let snapshot_for_start = self.services.snapshot.clone();
        let runtime = self.services.runtime.clone();
        cx.spawn_in(window, async move |weak, cx| {
            let ocr_installed = ocr_task
                .await
                .ok()
                .and_then(Result::ok)
                .is_some_and(|status| status.base_installed);
            match evaluate_snapshot_preflight(ocr_installed, has_model) {
                SnapshotPreflight::Ready => {
                    if let Some(snapshot) = snapshot_for_start {
                        let start_task =
                            runtime.spawn(mumo_core::snapshot::snapshot_start(snapshot));
                        if let Ok(Err(error)) = start_task.await {
                            let _ = weak.update_in(cx, |this, _, cx| this.show_error(error, cx));
                        }
                    }
                }
                SnapshotPreflight::MissingOcr => {
                    let _ = weak.update_in(cx, |this, window, cx| {
                        this.show_error(
                            ui_text!("workspace.window.snapshot_preflight.missing_ocr"),
                            cx,
                        );
                        this.open_settings(SettingsSection::Snapshot, window, cx);
                    });
                }
                SnapshotPreflight::MissingTranslationModel => {
                    let _ = weak.update_in(cx, |this, window, cx| {
                        this.show_error(
                            ui_text!("workspace.window.snapshot_preflight.missing_model"),
                            cx,
                        );
                        this.open_settings(SettingsSection::Models, window, cx);
                    });
                }
                SnapshotPreflight::MissingBoth => {
                    let _ = weak.update_in(cx, |this, window, cx| {
                        this.show_error(
                            ui_text!("workspace.window.snapshot_preflight.missing_both"),
                            cx,
                        );
                        this.open_settings(SettingsSection::Snapshot, window, cx);
                    });
                }
            }
        })
        .detach();
    }

    pub fn set_snapshot_model(&mut self, reference: &str, cx: &mut Context<Self>) {
        let Some(store) = &self.services.settings else {
            return;
        };
        let _ = store.patch(|settings| {
            let roles = settings
                .extra
                .entry("roleModels".into())
                .or_insert_with(|| json!({}));
            if let Some(roles) = roles.as_object_mut() {
                roles.insert("snapshot".into(), json!(reference));
            }
        });
        self.settings = store.snapshot();
        self.sync_snapshot();
        cx.notify();
    }

    /// Applies a language pair picked in the capture HUD to translate mode.
    pub fn set_snapshot_languages(&mut self, source: &str, target: &str, cx: &mut Context<Self>) {
        let Some(store) = &self.services.settings else {
            return;
        };
        let _ = store.patch(|settings| {
            let values = settings
                .extra
                .entry(Mode::Translate.id().into())
                .or_insert_with(|| json!({}));
            if let Some(values) = values.as_object_mut() {
                values.insert("source".into(), json!(source));
                values.insert("target".into(), json!(target));
            }
        });
        self.settings = store.snapshot();
        self.sync_snapshot();
        self.needs_composer_refresh = true;
        cx.notify();
    }

    pub(super) fn setup_state(&self, mode: Mode) -> ComposerSetupState {
        let active = self.active_model(mode);
        let configured_ref = self.pin(mode).or_else(|| {
            self.settings
                .extra
                .get("model")
                .and_then(serde_json::Value::as_str)
        });
        compute_setup_state(
            mode,
            self.has_any_provider,
            &self.models,
            active,
            self.reauth_provider_id.as_deref(),
            configured_ref,
        )
    }

    pub(super) fn refresh_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_model(self.mode);
        let setup_state = self.setup_state(self.mode);
        let mut display = make_display(
            self.mode,
            self.scheme,
            &self.palette_target,
            &self.settings,
            &self.models,
            active,
            self.quote.as_ref(),
            setup_state,
        );
        display.busy = self.loading.is_some()
            || self
                .session
                .as_ref()
                .is_some_and(|file| self.jobs.contains_key(&file.id));
        display.quote_text = self.quote.as_ref().map(|q| q.text.clone());
        display.quote_hidden_pickers = self
            .quote
            .as_ref()
            .is_some_and(|quote| quote.intent == "ask");
        display.adjustment_blocked = self.mode == Mode::Translate
            && self.quote.as_ref().is_some_and(|q| q.intent == "adjust")
            && active.is_some_and(|m| m.target.translation_only);
        if let Some(quote) = self.quote.as_ref().filter(|q| q.intent == "adjust") {
            let (_, target) = turn_config::pair(&self.settings, self.mode);
            let style =
                turn_config::string(self.settings.extra.get(self.mode.id()), "style", AUTO_STYLE);
            display.has_quote_change = self.mode == Mode::Translate
                && (self
                    .quote_origin_target
                    .as_deref()
                    .is_some_and(|origin| origin != target)
                    || (style != AUTO_STYLE && quote.style.as_deref() != Some(style)));
        }
        display.reading_attachment = self.reading_attachment;
        display.attachment = self
            .attachment
            .as_ref()
            .map(|file| (file.name.clone(), file.is_pdf()));
        self.composer.update(cx, |composer, cx| {
            composer.update_display(display, window, cx)
        });
        cx.notify();
    }

    fn pin(&self, mode: Mode) -> Option<&str> {
        self.settings
            .extra
            .get("roleModels")
            .and_then(|roles| roles[mode.id()].as_str())
    }

    pub(super) fn active_model(&self, mode: Mode) -> Option<&Model> {
        let id = self.session.as_ref().map(|file| file.id.as_str());
        let temporary = self
            .model_override
            .as_ref()
            .filter(|overridden| {
                overridden.session.as_deref() == id
                    && overridden.mode == mode
                    && overridden.pin.as_deref() == self.pin(mode)
            })
            .map(|overridden| overridden.reference.as_str());
        turn_config::resolved_model(
            mode,
            &self.models,
            &self.settings,
            self.session.as_ref(),
            temporary,
        )
    }

    pub(super) fn composer_event(
        &mut self,
        _: &Entity<Composer>,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::Send(text) => self.send(text.clone(), window, cx),
            ComposerEvent::SendBlocked(state) => self.handle_send_blocked(state, window, cx),
            ComposerEvent::Switch(mode) => self.switch_mode(*mode, window, cx),
            ComposerEvent::Choose(kind, selected) => self.choose(*kind, selected, window, cx),
            ComposerEvent::Swap => self.swap(window, cx),
            ComposerEvent::Attach => self.attach(window, cx),
            ComposerEvent::PasteImage => self.paste_image(window, cx),
            ComposerEvent::PasteClipboardImage(image) => {
                self.attach_clipboard_image(image.clone(), window, cx)
            }
            ComposerEvent::PasteClipboardPaths(paths) => self.attach_from_paths(paths, window, cx),
            ComposerEvent::ClearAttachment => {
                self.clear_attachment();
                self.refresh_composer(window, cx);
            }
            ComposerEvent::ClearQuote => {
                self.quote = None;
                self.quote_origin_target = None;
                self.refresh_composer(window, cx);
            }
            ComposerEvent::Settings => self.open_dialog(dialog::Page::Mode, window, cx),
            ComposerEvent::Providers => self.open_settings(SettingsSection::Providers, window, cx),
            ComposerEvent::AddProvider => self.open_add_provider(window, cx),
            ComposerEvent::Models => self.open_settings(SettingsSection::Models, window, cx),
            ComposerEvent::Reauth(provider_id) => {
                self.open_provider_settings(provider_id, window, cx)
            }
            ComposerEvent::OpenChatGptUsage => {
                if let Err(err) = open::that_detached(CHATGPT_USAGE_SETTINGS_URL) {
                    self.show_error(err.to_string(), cx);
                }
            }
            ComposerEvent::Styles => self.open_settings(SettingsSection::Styles, window, cx),
            ComposerEvent::DraftChanged => cx.notify(),
        }
    }

    /// Surfaces actionable feedback when the user presses Enter or clicks Send while setup is
    /// incomplete, opening the relevant settings screen while preserving the draft untouched.
    pub(super) fn handle_send_blocked(
        &mut self,
        state: &ComposerSetupState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match state {
            ComposerSetupState::NoProvider => {
                self.show_error(ui_text!("workspace.turn.setup_required.no_provider"), cx);
                self.open_add_provider(window, cx);
            }
            ComposerSetupState::ModelUnselected => {
                self.show_error(ui_text!("workspace.turn.setup_required.choose_model"), cx);
                self.open_settings(SettingsSection::Models, window, cx);
            }
            ComposerSetupState::ReauthRequired { provider_id } => {
                self.show_error(ui_text!("workspace.turn.setup_required.reauth"), cx);
                self.open_provider_settings(provider_id, window, cx);
            }
            ComposerSetupState::ModeNeedsCompatibleModel => {
                self.show_error(
                    ui_fmt!(
                        "workspace.turn.setup_required.mode_unavailable",
                        mode = crate::composer::mode_label(self.mode)
                    ),
                    cx,
                );
            }
            ComposerSetupState::Ready => {}
        }
    }

    pub(super) fn switch_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        self.quote = None;
        self.quote_origin_target = None;
        if self
            .attachment
            .as_ref()
            .is_some_and(|file| file.is_pdf() && mode != Mode::Translate)
        {
            self.clear_attachment();
        }
        self.refresh_composer(window, cx);
    }

    fn choose(
        &mut self,
        kind: PickerKind,
        selected: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            PickerKind::Model => {
                self.model_override = Some(ModelOverride {
                    session: self.session.as_ref().map(|file| file.id.clone()),
                    mode: self.mode,
                    pin: self.pin(self.mode).map(str::to_owned),
                    reference: selected.to_owned(),
                });
                if !self.settings.extra.contains_key("model") {
                    self.patch_settings(|settings| {
                        settings.extra.insert("model".into(), json!(selected));
                    });
                }
            }
            PickerKind::Style => {
                let mode = self.mode;
                let japanese_form = self
                    .active_model(mode)
                    .is_some_and(|model| model.local_profile.as_deref() == Some("plamo"));
                if !japanese_form
                    && mode == Mode::Translate
                    && self.quote.as_ref().is_some_and(|q| q.intent == "adjust")
                    && self.attachment.is_none()
                    && self
                        .active_model(Mode::Translate)
                        .is_none_or(|m| !m.target.translation_only)
                {
                    let next_style = selected.to_owned();
                    let draft = self.composer.read(cx).draft_value(cx);
                    self.patch_settings(|settings| {
                        mode_value(settings, mode)["style"] = json!(next_style.clone())
                    });
                    self.refresh_composer(window, cx);
                    self.send(draft, window, cx);
                    return;
                }
                self.patch_settings(|settings| {
                    mode_value(settings, mode)[if japanese_form {
                        "japaneseForm"
                    } else {
                        "style"
                    }] = json!(selected);
                });
            }
            PickerKind::Source | PickerKind::Target => {
                let (source, target) = turn_config::pair(&self.settings, self.mode);
                let (source, target) = match kind {
                    PickerKind::Source if selected == target && source != AUTO_SOURCE => {
                        (target.to_owned(), source.to_owned())
                    }
                    PickerKind::Source if selected == target => (
                        selected.to_owned(),
                        if selected == "英語" {
                            "日本語"
                        } else {
                            "英語"
                        }
                        .to_owned(),
                    ),
                    PickerKind::Source => (selected.to_owned(), target.to_owned()),
                    PickerKind::Target if selected == source => {
                        (target.to_owned(), source.to_owned())
                    }
                    _ => (source.to_owned(), selected.to_owned()),
                };
                self.set_languages(source, target);
            }
            PickerKind::LearnKind => {
                self.patch_settings(|settings| {
                    mode_value(settings, Mode::Learn)["kind"] = json!(selected);
                });
            }
            PickerKind::LearnLevel => {
                self.patch_settings(|settings| {
                    mode_value(settings, Mode::Learn)["level"] = json!(selected);
                });
            }
        }
        self.refresh_composer(window, cx);
        self.composer
            .update(cx, |composer, cx| composer.focus(window, cx));
    }

    fn swap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (source, target) = turn_config::pair(&self.settings, self.mode);
        if source == AUTO_SOURCE {
            return;
        }
        self.set_languages(target.to_owned(), source.to_owned());
        self.refresh_composer(window, cx);
    }

    fn set_languages(&mut self, source: String, target: String) {
        let mode = self.mode;
        self.patch_settings(move |settings| {
            let values = mode_value(settings, mode);
            values["source"] = json!(source);
            values["target"] = json!(target);
        });
    }

    pub(super) fn starters(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let draft = self.composer.read(cx).draft_value(cx);
        let has_draft = !crate::composer::should_show_starters(&draft);
        if self.mode != Mode::Translate
            && (has_draft || self.setup_state(self.mode) != ComposerSetupState::Ready)
        {
            return Vec::new();
        }
        let palette = self.palette;
        let hover = crate::motion::mix_color_oklch(
            palette.accent,
            palette.foreground,
            if self.scheme.is_dark() { 0.08 } else { 0.05 },
        );
        let pill = |id: &'static str, glyph: I, text: &'static str| {
            mumo_button(id, ButtonVariant::Secondary, ButtonSize::Sm, &palette)
                .bg(rgb(palette.accent.rgb()))
                .text_color(rgb(palette.accent_foreground.rgb()))
                .hover(move |s| s.bg(rgb(hover.rgb())))
                .px(px(12.))
                .font_weight(FontWeight::NORMAL)
                .child(icon(glyph, 14.))
                .child(text)
        };
        if self.mode == Mode::Translate {
            let paste_btn = pill(
                "paste",
                I::ClipboardText,
                ui_text!("workspace.composer.starters.clipboard"),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    this.composer.update(cx, |composer, cx| {
                        composer.insert_at_cursor(text, window, cx)
                    });
                }
            }))
            .into_any_element();
            if has_draft || self.setup_state(self.mode) != ComposerSetupState::Ready {
                return vec![paste_btn];
            }
            return vec![
                paste_btn,
                pill(
                    "document",
                    I::FileText,
                    ui_text!("workspace.composer.translate_pdf"),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.pick_attachment(super::attachment::Picker::Pdf, window, cx)
                }))
                .into_any_element(),
                pill(
                    "image",
                    I::Image,
                    ui_text!("workspace.composer.translate_image"),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.pick_attachment(super::attachment::Picker::Image, window, cx)
                }))
                .into_any_element(),
            ];
        }
        let entries: &[(I, &str, &str)] = match self.mode {
            Mode::Talk => &[
                (
                    I::ChatsCircle,
                    ui_text!("workspace.composer.starters.nuance"),
                    ui_text!("workspace.composer.starters.nuance_prompt"),
                ),
                (
                    I::Sparkle,
                    ui_text!("workspace.composer.starters.situation"),
                    ui_text!("workspace.composer.starters.situation_prompt"),
                ),
                (
                    I::ArrowBendUpLeft,
                    ui_text!("workspace.composer.starters.natural_reply"),
                    ui_text!("workspace.composer.starters.natural_reply_prompt"),
                ),
            ],
            _ => &[
                (
                    I::NotePencil,
                    ui_text!("workspace.composer.starters.proofreading"),
                    ui_text!("workspace.composer.starters.proofreading_prompt"),
                ),
                (
                    I::BookOpen,
                    ui_text!("workspace.composer.starters.etymology"),
                    ui_text!("workspace.composer.starters.etymology_prompt"),
                ),
                (
                    I::Question,
                    ui_text!("workspace.composer.starters.translation_exercise"),
                    ui_text!("workspace.composer.starters.translation_exercise_prompt"),
                ),
            ],
        };
        entries
            .iter()
            .enumerate()
            .map(|(index, &(glyph, label, prompt))| {
                let id = match index {
                    0 => "starter-first",
                    1 => "starter-second",
                    _ => "starter-third",
                };
                pill(id, glyph, label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.composer.update(cx, |composer, cx| {
                            composer.insert(prompt.into(), window, cx)
                        })
                    }))
                    .into_any_element()
            })
            .collect()
    }
}

fn style_leading(mark: &str) -> Option<PopoverLeading> {
    match StyleMark::parse(mark) {
        StyleMark::Emoji(e) => Some(PopoverLeading::Custom(e.to_owned().into())),
        StyleMark::Icon(name) => {
            I::from_pascal_name(name).map(|symbol| PopoverLeading::Icon(PhosphorIconLead(symbol)))
        }
    }
}

fn model_leading(model: &Model) -> PopoverLeading {
    if model.kind == ProviderKind::ManagedLocal || model.reference.starts_with("mumo-local:") {
        return PopoverLeading::Icon(PhosphorIconLead(I::HardDrives));
    }
    match model.kind {
        ProviderKind::Openai => PopoverLeading::MonoLogo("logos/openai.svg"),
        ProviderKind::Anthropic => PopoverLeading::ColorLogo("claude-color".into()),
        ProviderKind::Gemini => PopoverLeading::ColorLogo("gemini-color".into()),
        ProviderKind::Groq => PopoverLeading::MonoLogo("logos/groq.svg"),
        ProviderKind::Xai => PopoverLeading::MonoLogo("logos/xai.svg"),
        ProviderKind::Ollama => PopoverLeading::MonoLogo("logos/ollama.svg"),
        ProviderKind::OpenaiCompat | ProviderKind::AnthropicCompat => {
            if model.reference.starts_with("lmstudio:") {
                PopoverLeading::Icon(PhosphorIconLead(I::TerminalWindow))
            } else {
                PopoverLeading::Icon(PhosphorIconLead(I::Globe))
            }
        }
        ProviderKind::ManagedLocal => PopoverLeading::Icon(PhosphorIconLead(I::HardDrives)),
    }
}

pub(super) fn collect_style_marks(settings: &SettingsFile) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for s in PRESET_STYLES {
        map.insert(s.name.to_owned(), s.mark.to_owned());
    }
    for (name, mark) in JAPANESE_FORMS {
        map.insert(name.to_owned(), mark.to_owned());
    }
    for s in custom_styles(settings) {
        map.insert(s.name, s.mark);
    }
    map
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SnapshotPreflight {
    Ready,
    MissingOcr,
    MissingTranslationModel,
    MissingBoth,
}

/// Evaluates Snapshot readiness before entering region selection so missing prerequisites
/// are reported upfront instead of after dragging a region.
pub(crate) fn evaluate_snapshot_preflight(
    ocr_base_installed: bool,
    has_translation_model: bool,
) -> SnapshotPreflight {
    match (ocr_base_installed, has_translation_model) {
        (true, true) => SnapshotPreflight::Ready,
        (false, true) => SnapshotPreflight::MissingOcr,
        (true, false) => SnapshotPreflight::MissingTranslationModel,
        (false, false) => SnapshotPreflight::MissingBoth,
    }
}

/// Resolves the workspace/composer setup state cleanly into:
/// - NoProvider ("接続先を追加")
/// - ReauthRequired (re-auth CTA when the active/configured/sole provider needs OAuth reauth)
/// - ModeNeedsCompatibleModel (Talk/Learn with only translation-only models)
/// - ModelUnselected ("モデルを選ぶ")
/// - Ready
pub(crate) fn compute_setup_state(
    mode: Mode,
    has_any_provider: bool,
    models: &[Model],
    active: Option<&Model>,
    reauth_provider_id: Option<&str>,
    configured_model_ref: Option<&str>,
) -> ComposerSetupState {
    if let Some(active_model) = active {
        if reauth_provider_id == Some(active_model.target.provider_id.as_str()) {
            return ComposerSetupState::ReauthRequired {
                provider_id: active_model.target.provider_id.clone(),
            };
        }
        return ComposerSetupState::Ready;
    }
    let has_usable = models.iter().any(|model| model.usable_in(mode));
    if let Some(pid) = reauth_provider_id {
        let configured_targets_reauth = configured_model_ref
            .and_then(|r| r.split_once(':'))
            .is_some_and(|(prov, _)| prov == pid);
        let only_reauth_provider = models
            .iter()
            .filter(|m| m.usable_in(mode))
            .all(|m| m.target.provider_id == pid);
        if configured_targets_reauth || (has_usable && only_reauth_provider) || models.is_empty() {
            return ComposerSetupState::ReauthRequired {
                provider_id: pid.to_owned(),
            };
        }
    }
    if !has_any_provider && models.is_empty() {
        return ComposerSetupState::NoProvider;
    }
    if mode != Mode::Translate && !has_usable && !models.is_empty() {
        return ComposerSetupState::ModeNeedsCompatibleModel;
    }
    ComposerSetupState::ModelUnselected
}

#[allow(clippy::too_many_arguments)]
pub(super) fn make_display(
    mode: Mode,
    scheme: ColorScheme,
    palette: &ThemePalette,
    settings: &SettingsFile,
    models: &[Model],
    active: Option<&Model>,
    quote: Option<&QuoteInput>,
    setup_state: ComposerSetupState,
) -> ComposerDisplay {
    let (source, target) = turn_config::pair(settings, mode);
    let values = settings.extra.get(mode.id());
    let mut style = turn_config::string(values, "style", AUTO_STYLE).to_owned();
    let adjusting = mode == Mode::Translate && quote.is_some_and(|q| q.intent == "adjust");

    let mut style_disabled_reason = None;
    let mut style_manage_footer = true;
    let mut styles: Vec<Choice> = PRESET_STYLES
        .iter()
        .filter(|s| !adjusting || s.name != AUTO_STYLE)
        .map(|s| Choice {
            id: s.name.into(),
            label: s.name.into(),
            keywords: String::new(),
            leading: style_leading(s.mark),
            group: None,
            badge: None,
        })
        .chain(custom_styles(settings).into_iter().map(|s| Choice {
            id: s.name.clone(),
            label: s.name,
            keywords: String::new(),
            leading: style_leading(&s.mark),
            group: None,
            badge: None,
        }))
        .collect();

    if mode == Mode::Translate
        && let Some(model) = active
        && model.target.translation_only
    {
        match model.local_profile.as_deref() {
            Some("plamo") => {
                style_manage_footer = false;
                if target != "日本語" {
                    style = ui_text!("common.writing_style").into();
                    styles = Vec::new();
                    style_disabled_reason = Some(
                        ui_text!("workspace.composer.make_display.model_style_translation").into(),
                    );
                } else {
                    style = turn_config::string(
                        values,
                        "japaneseForm",
                        preferences::DEFAULT_JAPANESE_FORM,
                    )
                    .into();
                    styles = std::iter::once(Choice {
                        id: preferences::DEFAULT_JAPANESE_FORM.into(),
                        label: preferences::label(preferences::DEFAULT_JAPANESE_FORM).into(),
                        keywords: String::new(),
                        leading: style_leading("✨"),
                        group: None,
                        badge: None,
                    })
                    .chain(JAPANESE_FORMS.iter().map(|(name, mark)| Choice {
                        id: (*name).into(),
                        label: (*name).into(),
                        keywords: String::new(),
                        leading: style_leading(mark),
                        group: None,
                        badge: None,
                    }))
                    .collect();
                }
            }
            Some("hunyuan" | "index") => {}
            _ => {
                style_manage_footer = false;
                style = ui_text!("common.writing_style").into();
                styles = Vec::new();
                style_disabled_reason =
                    Some(ui_text!("workspace.composer.make_display.model_style_error").into());
            }
        }
    }

    if adjusting
        && style == AUTO_STYLE
        && let Some(first) = styles.first()
    {
        style = first.label.clone();
    }

    let target_choices: Vec<Choice> = LANGUAGES
        .iter()
        .map(|language| Choice {
            id: language.name.into(),
            label: crate::i18n::language_display_name(language).into(),
            keywords: crate::i18n::language_search_keywords(language),
            leading: language
                .flag
                .map(|code| PopoverLeading::Flag(code.to_owned())),
            group: None,
            badge: None,
        })
        .collect();
    let source_choices: Vec<Choice> = std::iter::once(Choice {
        id: AUTO_SOURCE.into(),
        label: crate::i18n::language_label_by_name(AUTO_SOURCE).into(),
        keywords: format!("{AUTO_SOURCE} auto automatic"),
        leading: Some(PopoverLeading::Icon(PhosphorIconLead(I::Sparkle))),
        group: None,
        badge: None,
    })
    .chain(target_choices.iter().cloned())
    .collect();

    let model_choices: Vec<Choice> = models
        .iter()
        .filter(|model| model.usable_in(mode))
        .map(|model| Choice {
            id: model.reference.clone(),
            label: model.name.clone(),
            keywords: format!("{} {}", model.provider_name, model.raw_model_id),
            leading: Some(model_leading(model)),
            group: Some(model.provider_name.clone()),
            badge: model
                .target
                .translation_only
                .then(|| ui_text!("common.translation_only").to_owned()),
        })
        .collect();

    let learn_kind = turn_config::string(values, "kind", preferences::CORRECTION);
    let learn_level = turn_config::string(values, "level", preferences::BEGINNER);
    let learn_kind_choices = [
        (preferences::CORRECTION, I::NotePencil),
        (preferences::EXPLAIN, I::BookOpen),
        (preferences::DRILL, I::Lightning),
    ]
    .into_iter()
    .map(|(v, glyph)| Choice {
        id: v.into(),
        label: preferences::label(v).into(),
        keywords: String::new(),
        leading: Some(PopoverLeading::Icon(PhosphorIconLead(glyph))),
        group: None,
        badge: None,
    })
    .collect();
    let learn_level_choices = [
        preferences::BEGINNER,
        preferences::INTERMEDIATE,
        preferences::ADVANCED,
    ]
    .into_iter()
    .map(|v| Choice::simple(v, preferences::label(v)))
    .collect();

    let style_label = styles
        .iter()
        .find(|choice| choice.id == style)
        .map_or_else(|| style.clone(), |choice| choice.label.clone());

    let active_is_chatgpt_oauth =
        active.is_some_and(|model| model.target.auth_mode == AuthMode::OAuth);
    let model_label = active.map_or_else(
        || match &setup_state {
            ComposerSetupState::NoProvider => ui_text!("composer.setup.add_provider").to_owned(),
            ComposerSetupState::ModelUnselected => {
                ui_text!("composer.setup.choose_model").to_owned()
            }
            ComposerSetupState::ReauthRequired { .. } => {
                ui_text!("composer.setup.reauth").to_owned()
            }
            ComposerSetupState::ModeNeedsCompatibleModel => {
                ui_text!("composer.setup.add_compatible_model").to_owned()
            }
            ComposerSetupState::Ready => ui_text!("common.choose_model").to_owned(),
        },
        |model| model.name.clone(),
    );

    ComposerDisplay {
        mode,
        scheme,
        palette: *palette,
        labels: [
            crate::i18n::language_label_by_name(source).into(),
            crate::i18n::language_label_by_name(target).into(),
            style_label,
            model_label,
            preferences::label(learn_kind).into(),
            preferences::label(learn_level).into(),
        ],
        selected_ids: [
            Some(source.into()),
            Some(target.into()),
            Some(style),
            active.map(|m| m.reference.clone()),
            Some(learn_kind.into()),
            Some(learn_level.into()),
        ],
        choices: [
            source_choices,
            target_choices,
            styles,
            model_choices,
            learn_kind_choices,
            learn_level_choices,
        ],
        can_swap: source != AUTO_SOURCE,
        style_disabled_reason,
        style_manage_footer,
        model_ready: active.is_some() && setup_state == ComposerSetupState::Ready,
        setup_state: setup_state.clone(),
        active_is_chatgpt_oauth,
        model_tooltip: active.map(|model| {
            if model.target.translation_only {
                ui_fmt!("workspace.composer.make_display.translation", model.name)
            } else {
                model.name.clone()
            }
        }),
        can_attach_image: setup_state == ComposerSetupState::Ready
            && active.is_some_and(|model| model.supports_image)
            && mode != Mode::Learn
            && (quote.is_none() || mode == Mode::Talk),
        can_attach_pdf: setup_state == ComposerSetupState::Ready
            && mode == Mode::Translate
            && active.is_some()
            && quote.is_none(),
        reading_attachment: false,
        busy: false,
        submit_on_enter: settings.enter_to_send,
        quote_text: None,
        quote_hidden_pickers: false,
        has_quote_change: false,
        adjustment_blocked: false,
        attachment: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mumo_core::byok::ProviderTarget;

    fn sample_model(provider_id: &str, id: &str, translation_only: bool) -> Model {
        Model {
            reference: format!("{provider_id}:{id}"),
            name: id.to_owned(),
            provider_name: provider_id.to_owned(),
            kind: ProviderKind::ManagedLocal,
            raw_model_id: id.to_owned(),
            target: ProviderTarget {
                provider_id: provider_id.to_owned(),
                kind: ProviderKind::ManagedLocal,
                base_url: String::new(),
                model: id.to_owned(),
                auth_mode: AuthMode::None,
                auth_header_name: None,
                auth_header_prefix: None,
                custom_headers: Vec::new(),
                query_params: Vec::new(),
                translation_only,
            },
            local_profile: translation_only.then(|| "plamo".to_owned()),
            supports_image: !translation_only,
            supports_pdf: false,
        }
    }

    #[test]
    fn setup_state_distinguishes_no_provider_model_unselected_reauth_and_mode_unavailable() {
        assert_eq!(
            compute_setup_state(Mode::Translate, false, &[], None, None, None),
            ComposerSetupState::NoProvider
        );
        assert_eq!(
            compute_setup_state(Mode::Translate, true, &[], None, None, None),
            ComposerSetupState::ModelUnselected
        );
        let plamo = sample_model("mumo-local", "plamo-0.8b", true);
        let plamo_slice = std::slice::from_ref(&plamo);
        assert_eq!(
            compute_setup_state(Mode::Translate, true, plamo_slice, None, None, None),
            ComposerSetupState::ModelUnselected
        );
        assert_eq!(
            compute_setup_state(Mode::Talk, true, plamo_slice, None, None, None),
            ComposerSetupState::ModeNeedsCompatibleModel
        );
        assert_eq!(
            compute_setup_state(Mode::Learn, true, plamo_slice, None, None, None),
            ComposerSetupState::ModeNeedsCompatibleModel
        );
        assert_eq!(
            compute_setup_state(Mode::Translate, true, plamo_slice, Some(&plamo), None, None),
            ComposerSetupState::Ready
        );
        // Active model belongs to expired OAuth provider -> ReauthRequired.
        let chatgpt = sample_model("chatgpt-oauth", "gpt-5", false);
        assert_eq!(
            compute_setup_state(
                Mode::Translate,
                true,
                std::slice::from_ref(&chatgpt),
                Some(&chatgpt),
                Some("chatgpt-oauth"),
                Some("chatgpt-oauth:gpt-5"),
            ),
            ComposerSetupState::ReauthRequired {
                provider_id: "chatgpt-oauth".into()
            }
        );
        // Configured model targets expired OAuth provider -> ReauthRequired.
        assert_eq!(
            compute_setup_state(
                Mode::Translate,
                true,
                plamo_slice,
                None,
                Some("chatgpt-oauth"),
                Some("chatgpt-oauth:gpt-5"),
            ),
            ComposerSetupState::ReauthRequired {
                provider_id: "chatgpt-oauth".into()
            }
        );
        // Talk mode with only PLaMo and an unrelated expired OAuth provider (not configured)
        // still reports ModeNeedsCompatibleModel rather than falsely blocking on unrelated reauth.
        assert_eq!(
            compute_setup_state(
                Mode::Talk,
                true,
                plamo_slice,
                None,
                Some("chatgpt-oauth"),
                None,
            ),
            ComposerSetupState::ModeNeedsCompatibleModel
        );
        // Multiple providers where Gemini is usable and ChatGPT is expired (unselected) -> ModelUnselected.
        let gemini = sample_model("gemini", "gemini-2.5-flash", false);
        let both = [gemini, chatgpt];
        assert_eq!(
            compute_setup_state(
                Mode::Translate,
                true,
                &both,
                None,
                Some("chatgpt-oauth"),
                None
            ),
            ComposerSetupState::ModelUnselected
        );
    }

    #[test]
    fn snapshot_preflight_reports_only_missing_prerequisites() {
        assert_eq!(
            evaluate_snapshot_preflight(true, true),
            SnapshotPreflight::Ready
        );
        assert_eq!(
            evaluate_snapshot_preflight(false, true),
            SnapshotPreflight::MissingOcr
        );
        assert_eq!(
            evaluate_snapshot_preflight(true, false),
            SnapshotPreflight::MissingTranslationModel
        );
        assert_eq!(
            evaluate_snapshot_preflight(false, false),
            SnapshotPreflight::MissingBoth
        );
    }
}
