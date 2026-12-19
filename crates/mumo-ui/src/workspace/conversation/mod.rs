mod display;
mod snapshot;

pub(super) use display::{ComposerModels, collect_style_marks, make_display};

use super::{ModelOverride, Workspace, dialog};
use crate::{
    composer::{AttachmentSupport, Composer, ComposerEvent, ComposerSetupState, PickerKind},
    settings::SettingsSection,
    turn_config::{self, Model},
};
use gpui_kit::{Context, Entity, Window};
use mumo_core::{
    byok::types::CHATGPT_USAGE_SETTINGS_URL,
    language::AUTO_SOURCE,
    storage::{
        Mode,
        config::{LanguagePair, ModeOption},
    },
};

impl Workspace {
    pub(super) fn setup_state(&self, mode: Mode) -> ComposerSetupState {
        let active = self.active_model(mode);
        let configured_ref = self
            .pin(mode)
            .or_else(|| self.settings.model_settings().shared());
        compute_setup_state(
            mode,
            self.has_any_provider,
            &self.models,
            active,
            self.reauth_provider_id.as_deref(),
            configured_ref,
        )
    }

    pub(super) fn attachment_support_for(
        &self,
        mode: Mode,
        setup: &ComposerSetupState,
    ) -> AttachmentSupport {
        if self.reading_attachment {
            return AttachmentSupport::NONE;
        }
        attachment_capabilities(
            mode,
            self.active_model(mode).map(|model| model.supports_image),
            self.quote.is_some(),
            setup,
        )
    }

    fn pin(&self, mode: Mode) -> Option<&str> {
        self.settings.model_settings().pin(mode.into())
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
            ComposerEvent::PasteAttachment => self.paste_attachment(true, window, cx),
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
                    self.show_chat_error(err.to_string(), cx);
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
                self.show_chat_error(ui_text!("workspace.turn.setup_required.no_provider"), cx);
                self.open_add_provider(window, cx);
            }
            ComposerSetupState::ModelUnselected => {
                self.show_chat_error(ui_text!("workspace.turn.setup_required.choose_model"), cx);
                self.open_settings(SettingsSection::Models, window, cx);
            }
            ComposerSetupState::ReauthRequired { provider_id } => {
                self.show_chat_error(ui_text!("workspace.turn.setup_required.reauth"), cx);
                self.open_provider_settings(provider_id, window, cx);
            }
            ComposerSetupState::ModeNeedsCompatibleModel => {
                self.show_chat_error(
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
                if !self.settings.model_settings().has_shared_setting() {
                    self.patch_settings(|settings| settings.set_shared_model(selected));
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
                    let draft = self.composer.read(cx).draft_value(cx);
                    self.patch_settings(|settings| settings.set_style(mode, selected));
                    self.refresh_composer(window, cx);
                    self.send(draft, window, cx);
                    return;
                }
                self.patch_settings(|settings| {
                    if japanese_form {
                        settings.set_japanese_form(mode, selected);
                    } else {
                        settings.set_style(mode, selected);
                    }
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
                    settings.set_mode_option(Mode::Learn, ModeOption::LearnKind, selected);
                });
            }
            PickerKind::LearnLevel => {
                self.patch_settings(|settings| {
                    settings.set_mode_option(Mode::Learn, ModeOption::LearnLevel, selected);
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
            settings.set_languages(
                mode,
                LanguagePair {
                    source: &source,
                    target: &target,
                },
            );
        });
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

/// `image_capability` is absent when there is no active model.
pub(super) fn attachment_capabilities(
    mode: Mode,
    image_capability: Option<bool>,
    has_quote: bool,
    setup: &ComposerSetupState,
) -> AttachmentSupport {
    if *setup != ComposerSetupState::Ready {
        return AttachmentSupport::NONE;
    }
    AttachmentSupport {
        image: image_capability == Some(true)
            && mode != Mode::Learn
            && (!has_quote || mode == Mode::Talk),
        pdf: mode == Mode::Translate && image_capability.is_some() && !has_quote,
    }
}

#[cfg(test)]
mod tests;
