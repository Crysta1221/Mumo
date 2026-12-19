use crate::components::button::ButtonLabelExt as _;
use crate::components::dialog::confirm_delete_dialog;

mod mode;
mod search;

use search::SearchState;

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, ParentElement, ScrollHandle, Styled, Subscription, Window,
    base::{
        FocusTrapElement,
        input::{InputAccessibility, InputEvent, InputState},
    },
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, DialogSize, mumo_button, mumo_dialog, mumo_icon_button,
    },
    composer::{mode_icon, mode_label},
    motion::rgba_alpha,
    typography::{TextRole, TextRoleExt},
};

use super::Workspace;

pub(crate) struct PendingAttachment {
    pub file: Option<super::attachment::Attachment>,
    pub text: String,
    pub preserve_draft: bool,
    pub model: crate::turn_config::Model,
    pub mode: mumo_core::storage::Mode,
    pub session: u64,
    pub request: u64,
}

pub(crate) enum Page {
    Mode,
    Search,
    ConfirmDelete(String),
    ConfirmAttachment(Box<PendingAttachment>),
}

pub(crate) struct Dialog {
    page: Page,
    focus: FocusHandle,
    entry: Option<Entity<InputState>>,
    mode_scroll: ScrollHandle,
    search: SearchState,
    _subscription: Option<Subscription>,
}

impl Dialog {
    pub fn open_for_workspace(
        page: Page,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let entry = match &page {
            Page::Search => Some(cx.new(|cx| {
                let label = ui_text!("search.query");
                let mut input = InputState::new(window, cx).placeholder(label);
                input.set_accessibility(
                    InputAccessibility::new(Some(gpui_kit::Role::TextInput))
                        .with_label(Some(label.into()))
                        .with_accessibility_id(Some("search-query".into())),
                );
                input
            })),
            _ => None,
        };
        let subscription = entry.as_ref().map(|entry| {
            cx.subscribe_in(
                entry,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let has_query = !input.read(cx).value().trim().is_empty();
                        if let Some(dialog) = &mut this.dialog {
                            dialog.search.reset_results();
                        }
                        if has_query {
                            this.load_search_bodies(window, cx);
                        }
                        cx.notify();
                    }
                },
            )
        });
        let focus = cx.focus_handle();
        if let Some(entry) = &entry {
            entry.update(cx, |entry, cx| entry.focus(window, cx));
        } else if matches!(page, Page::Mode | Page::ConfirmAttachment(_)) {
            focus.focus(window, cx);
        }

        Self {
            page,
            focus,
            entry,
            mode_scroll: ScrollHandle::new(),
            search: SearchState::default(),
            _subscription: subscription,
        }
    }

    pub(super) fn is_confirmation(&self) -> bool {
        matches!(
            self.page,
            Page::ConfirmDelete(_) | Page::ConfirmAttachment(_)
        )
    }

    pub fn render(
        &self,
        workspace: &Workspace,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> AnyElement {
        let palette = &workspace.palette;
        let scheme = workspace.scheme;

        if let Page::ConfirmAttachment(pending) = &self.page {
            let model = &pending.model;
            let local = model.target.provider_id == mumo_core::byok::MANAGED_LOCAL_PROVIDER_ID;
            let description = if local {
                ui_text!("workspace.attachment.confirm.local")
            } else {
                ui_text!("workspace.attachment.confirm.send")
            };
            let request = pending.request;
            return confirm_delete_dialog(
                "workspace-confirm-attachment",
                open,
                ui_text!("workspace.attachment.confirm.title"),
                description,
                if local {
                    ui_text!("workspace.attachment.confirm.continue")
                } else {
                    ui_text!("workspace.attachment.confirm.submit")
                },
                false,
                palette,
                scheme,
                cx.listener(|this, _, window, cx| this.cancel_dialog(window, cx)),
                cx.listener(move |this, _, window, cx| {
                    this.confirm_attachment(request, window, cx)
                }),
            );
        }

        if let Page::ConfirmDelete(id) = &self.page {
            let del_id = id.clone();
            let busy = workspace.jobs.contains_key(id);
            let title = workspace
                .sessions
                .iter()
                .find(|session| session.id == *id)
                .map_or("", |session| session.title.as_str());
            return confirm_delete_dialog(
                "workspace-confirm-delete",
                open,
                ui_text!("workspace.dialog.chat_delete"),
                ui_fmt!("workspace.dialog.chat_delete_history", title = title),
                ui_text!("common.delete"),
                busy,
                palette,
                scheme,
                cx.listener(|this, _, window, cx| this.cancel_dialog(window, cx)),
                cx.listener(move |this, _, window, cx| {
                    this.delete_session(del_id.clone(), window, cx)
                }),
            );
        }

        if matches!(self.page, Page::Search) {
            return self.render_search_dialog(workspace, open, window, cx);
        }

        let panel_height = (window.viewport_size().height - px(88.)).clamp(px(0.), px(576.));
        let header_height = px(52.);
        let footer_height = px(61.);
        let body_height = (panel_height - header_height - footer_height - px(2.)).max(px(0.));

        let (title, title_icon, max_w, body, footer): (
            String,
            Option<I>,
            f32,
            AnyElement,
            Option<AnyElement>,
        ) = match &self.page {
            Page::Mode => (
                ui_fmt!("workspace.dialog.settings", mode_label(workspace.mode)),
                Some(mode_icon(workspace.mode)),
                464.0,
                self.mode_content(workspace, body_height, cx),
                Some(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_end()
                        .h(footer_height)
                        .px(px(20.))
                        .border_t_1()
                        .border_color(rgba_alpha(palette.border, 0.5))
                        .child(
                            mumo_button(
                                "done-mode-settings",
                                ButtonVariant::Default,
                                ButtonSize::Default,
                                palette,
                            )
                            .text_label(ui_text!("common.done"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_dialog(window, cx)),
                            ),
                        )
                        .into_any_element(),
                ),
            ),
            Page::Search | Page::ConfirmDelete(_) | Page::ConfirmAttachment(_) => unreachable!(),
        };

        let header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .h(header_height)
            .px(px(20.))
            .border_b_1()
            .border_color(rgba_alpha(palette.border, 0.5))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when_some(title_icon, |row, glyph| {
                        row.child(
                            div()
                                .text_color(rgb(palette.muted_foreground.rgb()))
                                .child(icon(glyph, 16.)),
                        )
                    })
                    .child(
                        div()
                            .text_role(TextRole::SectionHeading)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    ),
            )
            .child(
                mumo_icon_button(
                    "close-workspace-dialog",
                    I::X,
                    ui_text!("common.close"),
                    ButtonSize::IconSm,
                    palette,
                )
                .text_color(rgb(palette.muted_foreground.rgb()))
                .on_click(cx.listener(|this, _, window, cx| this.cancel_dialog(window, cx))),
            );

        let panel = div()
            .id("workspace-dialog-focus")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .w_full()
            .child(header)
            .child(body)
            .when_some(footer, |root, footer_el| root.child(footer_el))
            .focus_trap("workspace-mode-dialog-focus", &self.focus);

        mumo_dialog(
            "workspace-modal",
            open,
            DialogSize::Center,
            palette,
            scheme,
            panel,
        )
        .max_width(max_w)
        .on_dismiss(cx.listener(|this, _, window, cx| this.cancel_dialog(window, cx)))
        .into_any_element()
    }
}

impl Workspace {
    fn confirm_attachment(&mut self, request: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Page::ConfirmAttachment(pending)) =
            self.dialog.as_mut().map(|dialog| &mut dialog.page)
        else {
            return;
        };
        if pending.request != request {
            return;
        }
        let Some(file) = pending.file.take() else {
            return;
        };
        let text = std::mem::take(&mut pending.text);
        let preserve = pending.preserve_draft;
        let valid = pending.session == self.session_request
            && request == self.attachment_request
            && pending.mode == self.mode;
        let model = pending.model.clone();
        self.close_dialog(window, cx);
        if !valid || self.active_model(self.mode) != Some(&model) {
            return;
        }
        self.attachment = Some(file);
        self.dispatch_approved_turn(text, None, preserve, window, cx);
    }

    pub(super) fn cancel_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_dialog(window, cx);
    }
}
