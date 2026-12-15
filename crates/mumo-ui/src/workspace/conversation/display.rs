//! Derived composer display, pickers, and quick-start actions.

use std::collections::HashMap;

use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled,
    Window, px, rgb,
};
use mumo_core::{
    byok::{
        MANAGED_LOCAL_PROVIDER_ID,
        types::{AuthMode, ProviderKind},
    },
    harness::types::QuoteInput,
    language::{AUTO_SOURCE, LANGUAGES},
    storage::{
        Mode, SettingsFile,
        config::{LanguagePair, ModeOption},
    },
    style::{AUTO_STYLE, JAPANESE_FORMS, PRESET_STYLES, StyleMark, custom_styles},
    theme::{ColorScheme, ThemePalette},
};

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{ButtonSize, ButtonVariant, PhosphorIconLead, PopoverLeading, mumo_button},
    composer::{Choice, ComposerDisplay, ComposerSetupState},
    preferences,
    turn_config::Model,
};

use super::{
    super::{Workspace, attachment},
    attachment_capabilities,
};

impl Workspace {
    pub(in crate::workspace) fn refresh_composer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.active_model(self.mode);
        let setup_state = self.setup_state(self.mode);
        let mut display = make_display(
            self.mode,
            self.scheme,
            &self.palette_target,
            &self.settings,
            ComposerModels {
                candidates: &self.models,
                active,
                setup_state,
            },
            self.quote.as_ref(),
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
            let values = self.settings.mode_settings(self.mode);
            let target = values.languages().target;
            let style = values.style();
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

    pub(in crate::workspace) fn starters(&self, cx: &Context<Self>) -> Vec<AnyElement> {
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
                    this.pick_attachment(attachment::Picker::Pdf, window, cx)
                }))
                .into_any_element(),
                pill(
                    "image",
                    I::Image,
                    ui_text!("workspace.composer.translate_image"),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.pick_attachment(attachment::Picker::Image, window, cx)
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
    if model.kind == ProviderKind::ManagedLocal
        || model
            .reference
            .strip_prefix(MANAGED_LOCAL_PROVIDER_ID)
            .is_some_and(|rest| rest.starts_with(':'))
    {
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

pub(in crate::workspace) fn collect_style_marks(
    settings: &SettingsFile,
) -> HashMap<String, String> {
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

pub(in crate::workspace) struct ComposerModels<'a> {
    pub candidates: &'a [Model],
    pub active: Option<&'a Model>,
    pub setup_state: ComposerSetupState,
}

pub(in crate::workspace) fn make_display(
    mode: Mode,
    scheme: ColorScheme,
    palette: &ThemePalette,
    settings: &SettingsFile,
    model_selection: ComposerModels<'_>,
    quote: Option<&QuoteInput>,
) -> ComposerDisplay {
    let ComposerModels {
        candidates: models,
        active,
        setup_state,
    } = model_selection;
    let attachment = attachment_capabilities(
        mode,
        active.map(|model| model.supports_image),
        quote.is_some(),
        &setup_state,
    );
    let values = settings.mode_settings(mode);
    let LanguagePair { source, target } = values.languages();
    let mut style = values.style().to_owned();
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
            translation_only: false,
        })
        .chain(custom_styles(settings).into_iter().map(|s| Choice {
            id: s.name.clone(),
            label: s.name,
            keywords: String::new(),
            leading: style_leading(&s.mark),
            group: None,
            translation_only: false,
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
                        ui_text!("workspace.composer.model_capabilities.model_style_translation")
                            .into(),
                    );
                } else {
                    style = values.japanese_form().into();
                    styles = std::iter::once(Choice {
                        id: preferences::DEFAULT_JAPANESE_FORM.into(),
                        label: preferences::label(preferences::DEFAULT_JAPANESE_FORM).into(),
                        keywords: String::new(),
                        leading: style_leading("✨"),
                        group: None,
                        translation_only: false,
                    })
                    .chain(JAPANESE_FORMS.iter().map(|(name, mark)| Choice {
                        id: (*name).into(),
                        label: (*name).into(),
                        keywords: String::new(),
                        leading: style_leading(mark),
                        group: None,
                        translation_only: false,
                    }))
                    .collect();
                }
            }
            Some("hunyuan" | "index") => {}
            _ => {
                style_manage_footer = false;
                style = ui_text!("common.writing_style").into();
                styles = Vec::new();
                style_disabled_reason = Some(
                    ui_text!("workspace.composer.model_capabilities.model_style_error").into(),
                );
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
            translation_only: false,
        })
        .collect();
    let source_choices: Vec<Choice> = std::iter::once(Choice {
        id: AUTO_SOURCE.into(),
        label: crate::i18n::language_label_by_name(AUTO_SOURCE).into(),
        keywords: format!("{AUTO_SOURCE} auto automatic"),
        leading: Some(PopoverLeading::Icon(PhosphorIconLead(I::Sparkle))),
        group: None,
        translation_only: false,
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
            translation_only: model.target.translation_only,
        })
        .collect();

    let learn_kind = values.option(ModeOption::LearnKind);
    let learn_level = values.option(ModeOption::LearnLevel);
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
        translation_only: false,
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
        setup_state,
        active_is_chatgpt_oauth,
        model_tooltip: active.map(|model| {
            if model.target.translation_only {
                ui_fmt!(
                    "workspace.composer.model_capabilities.translation",
                    model.name
                )
            } else {
                model.name.clone()
            }
        }),
        can_attach_image: attachment.image,
        can_attach_pdf: attachment.pdf,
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
