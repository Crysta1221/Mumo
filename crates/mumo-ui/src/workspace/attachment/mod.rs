mod runtime;

pub(super) use runtime::{Attachment, PDF_OPEN_ERROR_PREFIX, TurnResult, image_input, run_text};
use runtime::{from_clipboard_image, load_path, path_mime};

use gpui_kit::{
    Context, Div, ExternalPaths, FontWeight, InteractiveElement, ParentElement, Styled, Window,
    div, px, rgb,
};
use mumo_core::{storage::Mode, theme::ThemePalette};
use std::path::Path;

use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon_weighted},
    composer::{AttachmentSupport, ComposerEvent, ComposerSetupState},
    motion::rgba_alpha,
    settings::SettingsSection,
    typography::{TextRole, TextRoleExt},
};

use super::Workspace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AttachmentRequestToken {
    session: u64,
    seq: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttachmentDispatch {
    TranslateImmediately,
    StageInComposer,
    Blocked(AttachmentBlockReason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttachmentBlockReason {
    NoProvider,
    ModelUnselected,
    ReauthRequired,
    LearnModeUnsupported,
    UnsupportedImage,
    UnsupportedPdf,
}

/// Use the same rules for file selection, clipboard and drop.
pub(crate) fn decide_attachment_dispatch(
    mode: Mode,
    is_pdf: bool,
    setup_state: &ComposerSetupState,
    support: AttachmentSupport,
) -> AttachmentDispatch {
    if mode == Mode::Learn {
        return AttachmentDispatch::Blocked(AttachmentBlockReason::LearnModeUnsupported);
    }
    match setup_state {
        ComposerSetupState::NoProvider => {
            return AttachmentDispatch::Blocked(AttachmentBlockReason::NoProvider);
        }
        ComposerSetupState::ModelUnselected | ComposerSetupState::ModeNeedsCompatibleModel => {
            return AttachmentDispatch::Blocked(AttachmentBlockReason::ModelUnselected);
        }
        ComposerSetupState::ReauthRequired { .. } => {
            return AttachmentDispatch::Blocked(AttachmentBlockReason::ReauthRequired);
        }
        ComposerSetupState::Ready => {}
    }
    if is_pdf {
        if mode != Mode::Translate || !support.pdf {
            return AttachmentDispatch::Blocked(AttachmentBlockReason::UnsupportedPdf);
        }
        return AttachmentDispatch::TranslateImmediately;
    }
    if !support.image {
        return AttachmentDispatch::Blocked(AttachmentBlockReason::UnsupportedImage);
    }
    match mode {
        Mode::Translate => AttachmentDispatch::TranslateImmediately,
        Mode::Talk => AttachmentDispatch::StageInComposer,
        Mode::Learn => AttachmentDispatch::Blocked(AttachmentBlockReason::LearnModeUnsupported),
    }
}

#[derive(Clone, Copy)]
pub(super) enum Picker {
    Available,
    Pdf,
    Image,
}

impl Workspace {
    pub(super) fn clear_attachment(&mut self) {
        self.attachment_request = self.attachment_request.wrapping_add(1);
        self.reading_attachment = false;
        self.attachment = None;
    }

    fn begin_attachment(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AttachmentRequestToken> {
        if self.quiz_chat.is_some()
            || self.reading_attachment
            || self.loading.is_some()
            || self.dialog.is_some()
            || self.open_document.is_some()
            || self.open_text.is_some()
            || self
                .settings_view
                .as_ref()
                .is_some_and(|s| s.read(cx).is_open())
        {
            return None;
        }
        if self
            .session
            .as_ref()
            .is_some_and(|file| self.jobs.contains_key(&file.id))
        {
            self.show_error(ui_text!("workspace.attachment.blocked.busy"), cx);
            return None;
        }
        self.attachment_request = self.attachment_request.wrapping_add(1);
        self.reading_attachment = true;
        self.refresh_composer(window, cx);
        Some(AttachmentRequestToken {
            session: self.session_request,
            seq: self.attachment_request,
        })
    }

    pub(super) fn handle_blocked_attachment(
        &mut self,
        reason: AttachmentBlockReason,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match reason {
            AttachmentBlockReason::NoProvider => {
                self.open_add_provider(window, cx);
            }
            AttachmentBlockReason::ModelUnselected => {
                self.open_settings(SettingsSection::Models, window, cx);
            }
            AttachmentBlockReason::ReauthRequired => {
                if let Some(pid) = self.reauth_provider_id.clone() {
                    self.open_provider_settings(&pid, window, cx);
                } else {
                    self.open_settings(SettingsSection::Providers, window, cx);
                }
            }
            AttachmentBlockReason::LearnModeUnsupported => {
                self.show_error(ui_text!("workspace.attachment.blocked.learn_mode"), cx);
            }
            AttachmentBlockReason::UnsupportedImage => {
                self.show_error(
                    ui_text!("workspace.attachment.blocked.unsupported_image"),
                    cx,
                );
            }
            AttachmentBlockReason::UnsupportedPdf => {
                self.show_error(ui_text!("workspace.attachment.blocked.unsupported_pdf"), cx);
            }
        }
    }

    pub(super) fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_attachment(Picker::Available, window, cx);
    }

    pub(super) fn pick_attachment(
        &mut self,
        picker: Picker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = self.mode;
        let setup_state = self.setup_state(mode);
        let support_all = self.attachment_support_for(mode, &setup_state);
        let support = match picker {
            Picker::Available => support_all,
            Picker::Pdf => AttachmentSupport {
                image: false,
                pdf: support_all.pdf,
            },
            Picker::Image => AttachmentSupport {
                image: support_all.image,
                pdf: false,
            },
        };
        if !support.any() {
            let reason = match decide_attachment_dispatch(
                mode,
                matches!(picker, Picker::Pdf),
                &setup_state,
                support_all,
            ) {
                AttachmentDispatch::Blocked(reason) => reason,
                _ => AttachmentBlockReason::UnsupportedImage,
            };
            self.handle_blocked_attachment(reason, window, cx);
            return;
        }
        let Some(request) = self.begin_attachment(window, cx) else {
            return;
        };
        let runtime = self.services.runtime.clone();
        let dialog = file_dialog(window, support);
        cx.spawn_in(window, async move |this, cx| {
            let file = pick(dialog, &runtime, mode, support).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_attachment(request, mode, file, window, cx);
            });
        })
        .detach();
    }

    pub(super) fn attach_from_paths(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let [first] = paths.paths() else {
            self.show_error(ui_text!("workspace.attachment.single_file"), cx);
            return;
        };
        let first = first.clone();
        let mode = self.mode;
        self.load_attachment(window, cx, move || load_path(&first, mode));
    }

    fn load_attachment(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        load: impl FnOnce() -> Result<Attachment, String> + Send + 'static,
    ) {
        let mode = self.mode;
        let Some(request) = self.begin_attachment(window, cx) else {
            return;
        };
        let task = self.services.runtime.spawn_blocking(load);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.to_string())).map(Some);
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_attachment(request, mode, result, window, cx);
            });
        })
        .detach();
    }

    pub(super) fn paste_attachment(
        &mut self,
        translate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = cx.read_from_clipboard() else {
            self.show_error(ui_text!("workspace.attachment.empty_clipboard"), cx);
            return;
        };
        let text = item.text();
        match ComposerEvent::clipboard_file(item) {
            Some(ComposerEvent::PasteClipboardPaths(paths)) => {
                self.attach_from_paths(&paths, window, cx)
            }
            Some(ComposerEvent::PasteClipboardImage(image)) => {
                self.attach_clipboard_image(image, window, cx)
            }
            _ if self.mode == Mode::Translate => {
                let Some(text) = text.filter(|t| !t.trim().is_empty()) else {
                    self.show_error(ui_text!("workspace.attachment.empty_clipboard"), cx);
                    return;
                };
                if !translate {
                    self.composer.update(cx, |composer, cx| {
                        composer.insert_at_cursor(text, window, cx)
                    });
                } else if self.quote.is_none() && self.attachment.is_none() {
                    self.load_attachment(window, cx, move || runtime::clipboard_text(text));
                }
            }
            _ => self.show_error(
                ui_text!("workspace.attachment.paste_image.clipboard_image"),
                cx,
            ),
        }
    }

    pub(super) fn attach_clipboard_image(
        &mut self,
        image: gpui_kit::Image,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = self.mode;
        let setup_state = self.setup_state(mode);
        let support = self.attachment_support_for(mode, &setup_state);
        if let AttachmentDispatch::Blocked(reason) =
            decide_attachment_dispatch(mode, false, &setup_state, support)
        {
            self.handle_blocked_attachment(reason, window, cx);
            return;
        }
        self.load_attachment(window, cx, move || from_clipboard_image(image));
    }

    fn finish_attachment(
        &mut self,
        request: AttachmentRequestToken,
        mode: Mode,
        result: Result<Option<Attachment>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = AttachmentRequestToken {
            session: self.session_request,
            seq: self.attachment_request,
        };
        if current != request {
            return;
        }
        self.reading_attachment = false;
        match result {
            Ok(Some(file)) if self.mode == mode => {
                let is_pdf = file.is_document();
                let setup_state = self.setup_state(mode);
                let support = self.attachment_support_for(mode, &setup_state);
                match decide_attachment_dispatch(mode, is_pdf, &setup_state, support) {
                    AttachmentDispatch::TranslateImmediately => {
                        self.attachment = Some(file);
                        self.send_attachment(window, cx);
                        // The turn refreshes the composer on success. If dispatch was blocked,
                        // make the staged file visible instead of leaving the reading indicator.
                        if self.attachment.is_some() {
                            self.refresh_composer(window, cx);
                        }
                    }
                    AttachmentDispatch::StageInComposer => {
                        self.attachment = Some(file);
                        self.refresh_composer(window, cx);
                    }
                    AttachmentDispatch::Blocked(reason) => {
                        self.refresh_composer(window, cx);
                        self.handle_blocked_attachment(reason, window, cx);
                        return;
                    }
                }
                if self.dialog.is_none() {
                    self.composer
                        .update(cx, |composer, cx| composer.focus(window, cx));
                }
                return;
            }
            Err(error) if self.mode == mode => {
                self.show_error(error, cx);
            }
            _ => {}
        }
        self.refresh_composer(window, cx);
    }
}

pub(super) fn accepts_drop(path: &Path, support: AttachmentSupport) -> bool {
    match path_mime(path) {
        Some("application/pdf" | "text/plain") => support.pdf,
        Some(_) => support.image,
        None => false,
    }
}

pub(super) fn file_drop_overlay(
    mode: Mode,
    support: AttachmentSupport,
    palette: &ThemePalette,
) -> Div {
    let verb = if mode == Mode::Translate {
        ui_text!("common.translate")
    } else {
        ui_text!("workspace.attachment.drop_verb")
    };
    let overlays = [
        (
            AttachmentSupport {
                image: true,
                pdf: false,
            },
            I::Image,
            ui_text!("workspace.attachment.images"),
        ),
        (
            AttachmentSupport {
                image: false,
                pdf: true,
            },
            I::FilePdf,
            ui_text!("workspace.attachment.documents"),
        ),
        (
            AttachmentSupport {
                image: true,
                pdf: true,
            },
            I::UploadSimple,
            ui_text!("workspace.attachment.files"),
        ),
    ];
    div().absolute().inset_0().children(
        overlays
            .into_iter()
            .filter(|(kind, _, _)| (!kind.image || support.image) && (!kind.pdf || support.pdf))
            .map(|(kind, glyph, label)| {
                div()
                    .absolute()
                    .inset_0()
                    .p(px(12.))
                    .opacity(0.0)
                    .drag_over::<ExternalPaths>(move |style, files, _, _| {
                        let mut present = AttachmentSupport::NONE;
                        for path in files.paths() {
                            present.image |= support.image
                                && accepts_drop(
                                    path,
                                    AttachmentSupport {
                                        image: true,
                                        pdf: false,
                                    },
                                );
                            present.pdf |= support.pdf
                                && accepts_drop(
                                    path,
                                    AttachmentSupport {
                                        image: false,
                                        pdf: true,
                                    },
                                );
                            if present == support {
                                break;
                            }
                        }
                        if present == kind {
                            style.opacity(1.0)
                        } else {
                            style
                        }
                    })
                    .bg(rgba_alpha(palette.content, 0.90))
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(16.))
                            .rounded(px(18.))
                            .border_2()
                            .border_dashed()
                            .border_color(rgba_alpha(palette.primary, 0.55))
                            .bg(rgba_alpha(palette.primary, 0.05))
                            .child(
                                div()
                                    .text_color(rgb(palette.primary.rgb()))
                                    .child(icon_weighted(glyph, 48., PhosphorWeight::Light)),
                            )
                            .child(
                                div()
                                    .text_role(TextRole::SmallHeading)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(palette.foreground.rgb()))
                                    .child(ui_fmt!(
                                        "workspace.attachment.drop_hint",
                                        label = label,
                                        verb = verb
                                    )),
                            ),
                    )
            }),
    )
}

fn file_dialog(window: &Window, support: AttachmentSupport) -> rfd::AsyncFileDialog {
    let dialog = rfd::AsyncFileDialog::new()
        .set_parent(window)
        .set_title(ui_text!("workspace.attachment.attach_file"));
    let dialog = if support.pdf {
        let mut extensions = vec!["pdf"];
        extensions.extend_from_slice(runtime::TEXT_EXTENSIONS);
        if support.image {
            extensions.extend(["png", "jpg", "jpeg", "webp", "gif"]);
        }
        dialog
            .add_filter(ui_text!("workspace.attachment.files"), &extensions)
            .add_filter(
                ui_text!("workspace.attachment.text"),
                runtime::TEXT_EXTENSIONS,
            )
    } else {
        dialog
    };
    let dialog = if support.pdf {
        dialog.add_filter("PDF", &["pdf"])
    } else {
        dialog
    };
    let dialog = if support.image {
        dialog.add_filter(
            ui_text!("workspace.attachment.images"),
            &["png", "jpg", "jpeg", "webp", "gif"],
        )
    } else {
        dialog
    };
    dialog.add_filter(ui_text!("workspace.attachment.all_files"), &["*"])
}

async fn pick(
    dialog: rfd::AsyncFileDialog,
    runtime: &tokio::runtime::Handle,
    mode: Mode,
    support: AttachmentSupport,
) -> Result<Option<Attachment>, String> {
    let Some(file) = dialog.pick_file().await else {
        return Ok(None);
    };
    let path = file.path().to_owned();
    if !accepts_drop(&path, support) {
        return Err(ui_text!("workspace.attachment.file_read.file_attachment_error").into());
    }
    runtime
        .spawn_blocking(move || load_path(&path, mode))
        .await
        .map_err(|err| err.to_string())?
        .map(Some)
}

#[cfg(test)]
mod tests;
