use crate::typography::{TextRole, TextRoleExt};

use super::{Composer, ComposerEvent};
use crate::components::MumoPopover;
use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{ButtonSize, mumo_icon_button, with_tooltip},
    motion::{hover_bg, hover_strong_bg, rgba_alpha},
};
use gpui_kit::{
    Anchor, AnyElement, Context, Hsla, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement as _, Styled, base::PopoverState, div, prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::storage::Mode;

impl ComposerEvent {
    pub(crate) fn clipboard_file(item: gpui_kit::ClipboardItem) -> Option<Self> {
        let mut image = None;
        for entry in item.into_entries() {
            match entry {
                // Prefer the original file over an image preview or path string.
                gpui_kit::ClipboardEntry::ExternalPaths(paths) if !paths.paths().is_empty() => {
                    return Some(Self::PasteClipboardPaths(paths));
                }
                gpui_kit::ClipboardEntry::Image(img) if image.is_none() => image = Some(img),
                _ => {}
            }
        }
        image.map(Self::PasteClipboardImage)
    }
}

impl Composer {
    pub(super) fn attach_control(&self, cx: &Context<Self>) -> AnyElement {
        let palette = &self.display.palette;
        let is_translate = self.display.mode == Mode::Translate;
        let quote_active = self.display.quote_text.is_some();
        let enabled = !self.display.busy
            && self.display.mode != Mode::Learn
            && !(is_translate && quote_active)
            && self.display.model_ready
            && (self.display.can_attach_image || (is_translate && self.display.can_attach_pdf));
        let tip: &'static str = if self.display.busy {
            ui_text!("workspace.attachment.blocked.busy")
        } else if self.display.mode == Mode::Learn {
            ui_text!("composer.attachments.translation_chat_attachment")
        } else if is_translate && quote_active {
            ui_text!("composer.attachments.translation_attachment_error")
        } else if !self.display.model_ready {
            match &self.display.setup_state {
                super::ComposerSetupState::NoProvider => ui_text!("composer.setup.no_provider_tip"),
                super::ComposerSetupState::ReauthRequired { .. } => {
                    ui_text!("composer.setup.reauth_tip")
                }
                super::ComposerSetupState::ModeNeedsCompatibleModel => {
                    ui_text!("composer.setup.add_compatible_model")
                }
                _ => {
                    if is_translate {
                        ui_text!("composer.attachments.translation_model_select_required")
                    } else {
                        ui_text!("composer.attachments.pdf_image_support_model")
                    }
                }
            }
        } else if !enabled {
            ui_text!("composer.attachments.pdf_image_support_model")
        } else {
            ui_text!("composer.attach_file")
        };

        if !enabled || self.display.reading_attachment {
            let btn = mumo_icon_button(
                "attach",
                I::Paperclip,
                ui_text!("composer.attach_file"),
                ButtonSize::Icon,
                palette,
            )
            .text_color(rgb(palette.muted_foreground.rgb()))
            .disabled(true)
            .opacity(0.50);
            return with_tooltip(
                div().id("attach-disabled-wrap").child(btn),
                "attach-disabled-tip",
                tip,
                palette,
            )
            .into_any_element();
        }

        let palette_copy = *palette;
        let weak = cx.weak_entity();
        let upload_label = if is_translate {
            ui_text!("composer.attachments.translate_file")
        } else {
            ui_text!("composer.attachments.file_upload")
        };
        let paste_label = if is_translate {
            ui_text!("composer.attachments.translate_clipboard")
        } else {
            ui_text!("composer.attachments.image")
        };

        MumoPopover::new("attach-menu-popover")
            .anchor(Anchor::BottomLeft)
            .offset(px(8.))
            .trigger_with(move |open, _, _| {
                let hover = hover_bg(&palette_copy);
                let active_bg = hover_strong_bg(&palette_copy);
                let fg: Hsla = rgb(palette_copy.foreground.rgb()).into();
                let muted: Hsla = rgb(palette_copy.muted_foreground.rgb()).into();
                let btn = gpui_kit::base::Button::new("attach")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(36.))
                    .h(px(36.))
                    .rounded_full()
                    .cursor_pointer()
                    .accessibility_label(ui_text!("composer.attach_file"))
                    .text_color(if open { fg } else { muted })
                    .when(open, |b| b.bg(active_bg))
                    .when(!open, |b| b.hover(move |s| s.bg(hover).text_color(fg)))
                    .child(icon(I::Paperclip, 16.));
                if open {
                    btn.into_any_element()
                } else {
                    with_tooltip(btn, "attach-tip", tip, &palette_copy).into_any_element()
                }
            })
            .content(move |_, _window, cx| {
                let popover_weak = cx.weak_entity();
                let dark = palette_copy.is_dark();
                let ring = rgba_alpha(palette_copy.foreground, if dark { 0.10 } else { 0.05 });
                let hover = hover_bg(&palette_copy);
                let fg: Hsla = rgb(palette_copy.foreground.rgb()).into();
                let muted_fg: Hsla = rgb(palette_copy.muted_foreground.rgb()).into();
                let weak_up = weak.clone();
                let weak_paste = weak.clone();
                let pop_up = popover_weak.clone();
                let pop_paste = popover_weak.clone();

                div()
                    .flex()
                    .flex_col()
                    .min_w(px(204.))
                    .rounded(px(18.))
                    .bg(rgb(palette_copy.popover.rgb()))
                    .text_color(rgb(palette_copy.popover_foreground.rgb()))
                    .border_1()
                    .border_color(ring)
                    .shadow_lg()
                    .p(px(4.))
                    .child(
                        div()
                            .id("attach-upload-item")
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .h(px(36.))
                            .px(px(12.))
                            .rounded(px(14.))
                            .cursor_pointer()
                            .text_role(TextRole::InteractiveItem)
                            .hover(move |s| s.bg(hover).text_color(fg))
                            .child(div().text_color(muted_fg).child(icon(I::UploadSimple, 16.)))
                            .child(upload_label)
                            .on_click(move |_, window, cx| {
                                if let Some(pop) = pop_up.upgrade() {
                                    let _: () = pop.update(cx, |p: &mut PopoverState, cx| {
                                        p.dismiss(window, cx);
                                    });
                                }
                                let _ = weak_up.update(cx, |_, cx| {
                                    cx.emit(ComposerEvent::Attach);
                                });
                            }),
                    )
                    .child(
                        div()
                            .id("attach-paste-item")
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .h(px(36.))
                            .px(px(12.))
                            .rounded(px(14.))
                            .cursor_pointer()
                            .text_role(TextRole::InteractiveItem)
                            .hover(move |s| s.bg(hover).text_color(fg))
                            .child(div().text_color(muted_fg).child(icon(I::Clipboard, 16.)))
                            .child(div().flex_1().child(paste_label))
                            .child(
                                div()
                                    .text_role(TextRole::Helper)
                                    .text_color(muted_fg)
                                    .child("Ctrl+V"),
                            )
                            .on_click(move |_, window, cx| {
                                if let Some(pop) = pop_paste.upgrade() {
                                    let _: () = pop.update(cx, |p: &mut PopoverState, cx| {
                                        p.dismiss(window, cx);
                                    });
                                }
                                let _ = weak_paste.update(cx, |_, cx| {
                                    cx.emit(ComposerEvent::PasteAttachment);
                                });
                            }),
                    )
            })
            .into_any_element()
    }
}
