use std::time::{Duration, Instant};

use gpui_kit::{
    AppContext as _, Context, Div, Entity, Focusable, FontWeight, Hsla, InteractiveElement,
    ParentElement, PathBuilder, ScrollHandle, StatefulInteractiveElement as _, Styled,
    Subscription, Window,
    base::{
        SelectableText,
        input::{InputAccessibility, InputEvent, Textarea, TextareaState},
    },
    canvas, div, point,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    document::translate_passage, harness::types::RunTurnInput, paths::AppPaths, theme::ThemePalette,
};
use tokio_util::sync::CancellationToken;

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{ButtonSize, ButtonVariant, SmoothScrollExt, mumo_button, mumo_icon_button},
    motion::{EASE_OUT, entrance, rgba_alpha},
};

use super::{DocumentEvent, DocumentView};

pub(super) struct PassageEditor {
    pub(super) selected: Option<(usize, usize)>,
    pub(super) draft: bool,
    pub(super) input: Entity<TextareaState>,
    scroll: ScrollHandle,
    opened_at: Option<Instant>,
    closing: Option<((usize, usize), Instant)>,
    _field_events: [Subscription; 3],
    suggestion: Option<String>,
    pending: Option<CancellationToken>,
    translation: Option<(AppPaths, RunTurnInput)>,
}

impl Drop for PassageEditor {
    fn drop(&mut self) {
        if let Some(pending) = &self.pending {
            pending.cancel();
        }
    }
}

impl PassageEditor {
    pub(super) fn new(window: &mut Window, cx: &mut Context<DocumentView>) -> Self {
        let input = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx).auto_grow(1, 12);
            field.set_accessibility(
                InputAccessibility::new(None)
                    .with_label(Some(ui_text!("common.translation").into()))
                    .with_accessibility_id(Some("pdf-translation-input".into())),
            );
            field
        });
        let focus = input.read(cx).focus_handle(cx);
        let events = [
            cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.on_focus(&focus, window, |_, _, cx| cx.notify()),
            cx.on_blur(&focus, window, |_, _, cx| cx.notify()),
        ];
        Self {
            selected: None,
            draft: false,
            input,
            scroll: ScrollHandle::new(),
            opened_at: None,
            closing: None,
            _field_events: events,
            suggestion: None,
            pending: None,
            translation: None,
        }
    }
}

impl DocumentView {
    pub(crate) fn set_passage_model(&mut self, paths: AppPaths, input: RunTurnInput) {
        self.editor.translation = Some((paths, input));
    }

    pub(super) fn close_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pending) = self.editor.pending.take() {
            pending.cancel();
        }
        if let Some(selection) = self.editor.selected.take() {
            self.editor.closing = Some((selection, Instant::now()));
            self.editor.draft = false;
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn select_passage(
        &mut self,
        page: usize,
        block: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.selected == Some((page, block)) {
            return;
        }
        let first = self.editor.selected.is_none();
        self.close_editor(window, cx);
        if first {
            self.editor.opened_at = Some(Instant::now());
        }
        self.editor.closing = None;
        self.editor.suggestion = None;
        self.editor.selected = Some((page, block));
        self.hand = false;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn toggle_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((page, block)) = self.editor.selected else {
            return;
        };
        if self.editor.draft {
            self.finish_draft(window, cx);
        } else {
            let text = self.reply.pages[page].blocks[block].translation.clone();
            self.editor.input.update(cx, |input, cx| {
                input.set_value(text, window, cx);
                input.focus(window, cx);
            });
            self.editor.draft = true;
            cx.notify();
        }
    }

    pub(super) fn finish_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.draft = false;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn apply_passage(&mut self, text: String, cx: &mut Context<Self>) {
        let Some((page, block)) = self.editor.selected else {
            return;
        };
        let translation = &mut self.reply.pages[page].blocks[block].translation;
        if text == *translation || text.trim().is_empty() {
            return;
        }
        *translation = text;
        self.editor.suggestion = None;
        self.revision[page] += 1;
        self.images.clear_page(page, cx);
        cx.emit(DocumentEvent::Changed(self.reply.clone()));
        cx.notify();
    }

    fn request_passage(&mut self, alternative: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((page, block)) = self.editor.selected else {
            return;
        };
        if self.editor.pending.is_some() || self.editor.draft {
            return;
        }
        let Some((paths, input)) = self.editor.translation.clone() else {
            self.show_toast(
                ui_text!("pdf.editor.request_passage.translation_model_select_required").into(),
                crate::components::ToastTone::Error,
                cx,
            );
            return;
        };
        let pages = self.reply.pages.clone();
        let token = CancellationToken::new();
        self.editor.pending = Some(token.clone());
        let cancel = token.clone();
        let task = self.runtime.spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => Ok(String::new()),
                result = translate_passage(&paths, input, &pages, page, block, alternative) => result,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await.unwrap_or_else(|error| Err(error.to_string()));
            let _ = this.update_in(cx, |this, _, cx| {
                if token.is_cancelled() {
                    return;
                }
                this.editor.pending = None;
                match result {
                    Ok(text) if text == this.reply.pages[page].blocks[block].translation => {
                        this.show_toast(
                            ui_text!("pdf.editor.request_passage.translation_result").into(),
                            crate::components::ToastTone::Info,
                            cx,
                        );
                    }
                    Ok(text) if !text.trim().is_empty() => this.editor.suggestion = Some(text),
                    Ok(_) => this.show_toast(
                        ui_text!("pdf.editor.request_passage.translation").into(),
                        crate::components::ToastTone::Error,
                        cx,
                    ),
                    Err(error) => this.show_toast(error, crate::components::ToastTone::Error, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_editor(
        &self,
        width: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let (selection, changed_at, closing) = match (self.editor.selected, self.editor.closing) {
            (Some(selection), _) => (selection, self.editor.opened_at, false),
            (None, Some((selection, since))) => (selection, Some(since), true),
            (None, None) => return None,
        };
        let (page, index) = selection;
        let block = &self.reply.pages[page].blocks[index];
        let p = self.palette;
        let draft = self.editor.draft;
        let working = self.editor.pending.is_some();
        let can_alternate = self
            .editor
            .translation
            .as_ref()
            .and_then(|(_, input)| input.mode_targets.translate.provider.as_ref())
            .is_some_and(|provider| !provider.translation_only);
        let progress = entrance(
            changed_at,
            Instant::now(),
            Duration::ZERO,
            Duration::from_millis(140),
            EASE_OUT,
            window,
            cx,
        );

        let progress = if closing { 1. - progress } else { progress };
        if closing && progress <= 0. {
            return None;
        }
        let focused = self
            .editor
            .input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);

        Some(
            div()
                .absolute()
                .when(!closing, |panel| panel.occlude())
                .flex()
                .flex_col()
                .bg(rgb(p.card.rgb()))
                .opacity(progress)
                .border_color(rgb(p.input.rgb()))
                .when_else(
                    width >= 640.,
                    |panel| {
                        panel
                            .top_0()
                            .bottom_0()
                            .right(px(-12. * (1. - progress)))
                            .w(px(if width >= 1024. { 384. } else { 320. }))
                            .border_l_1()
                    },
                    |panel| {
                        panel
                            .left_0()
                            .right_0()
                            .bottom(px(-8. * (1. - progress)))
                            .h(gpui_kit::relative(0.48))
                            .border_t_1()
                    },
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(16.))
                        .pt(px(12.))
                        .pb(px(4.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(ui_text!("pdf.editor.edit_translation")))
                        .child(
                            mumo_icon_button(
                                "finish-edit",
                                I::X,
                                ui_text!("pdf.editor.render_editor.edit"),
                                ButtonSize::IconSm,
                                &p,
                            )
                            .disabled(closing)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_editor(window, cx)),
                            ),
                        ),
                )
                .child(
                    div()
                        .id("pdf-editor-body")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .smooth_scroll(&self.editor.scroll)
                        .px(px(16.))
                        .py(px(8.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(16.))
                                .child(passage(ui_text!("common.source_text"), block.source.clone(), &p))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(passage_label(ui_text!("common.translation"), &p))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .gap(px(4.))
                                                        .child(
                                                            mumo_icon_button(
                                                                "pdf-toggle-draft",
                                                                if draft {
                                                                    I::X
                                                                } else {
                                                                    I::PencilSimple
                                                                },
                                                                if draft {
                                                                    ui_text!("pdf.editor.cancel_edit")
                                                                } else {
                                                                    ui_text!("pdf.editor.edit_translation_directly")
                                                                },
                                                                ButtonSize::IconSm,
                                                                &p,
                                                            )
                                                            .disabled(working || closing)
                                                            .on_click(cx.listener(
                                                                |this, _, window, cx| {
                                                                    this.toggle_draft(window, cx)
                                                                },
                                                            )),
                                                        )
                                                        .when(draft, |row| {
                                                            row.child(
                                                                mumo_icon_button(
                                                                    "save-edit",
                                                                    I::Check,
                                                                    ui_text!("pdf.editor.apply_translation"),
                                                                    ButtonSize::IconSm,
                                                                    &p,
                                                                )
                                                                .disabled(
                                                                    self.editor
                                                                        .input
                                                                        .read(cx)
                                                                        .value()
                                                                        .trim()
                                                                        .is_empty(),
                                                                )
                                                                .on_click(cx.listener(
                                                                    |this, _, window, cx| {
                                                                        let text = this
                                                                            .editor
                                                                            .input
                                                                            .read(cx)
                                                                            .value()
                                                                            .to_string();
                                                                        this.apply_passage(
                                                                            text, cx,
                                                                        );
                                                                        this.finish_draft(
                                                                            window, cx,
                                                                        );
                                                                    },
                                                                )),
                                                            )
                                                        }),
                                                ),
                                        )
                                        .child(
                                            passage_box()
                                                .id("pdf-translation-field")
                                                .min_h(px(48.))
                                                .when_else(
                                                    draft,
                                                    |body| {
                                                        body.p(px(10.))
                                                            .border_2()
                                                            .border_color(if focused {
                                                                rgb(p.ring.rgb()).into()
                                                            } else {
                                                                rgba_alpha(p.foreground, 0.5)
                                                            })
                                                            .bg(rgba_alpha(p.input, 0.30))
                                                            .child(Textarea::new(
                                                                &self.editor.input,
                                                            ))
                                                    },
                                                    |body| {
                                                        body.p(px(12.))
                                                            .bg(rgb(p.card.rgb()))
                                                            .child(passage_outline(
                                                                rgb(p.input.rgb()).into(),
                                                            ))
                                                            .child(SelectableText::new(
                                                                "pdf-live-translation",
                                                                block.translation.clone(),
                                                            ))
                                                    },
                                                ),
                                        ),
                                )
                                .children(
                                    self.editor
                                        .suggestion
                                        .as_ref()
                                        .map(|text| passage(ui_text!("pdf.editor.ai_suggestion"), text.clone(), &p)),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .p(px(12.))
                        .border_t_1()
                        .border_color(rgb(p.input.rgb()))
                        .children(working.then(|| passage_label(ui_text!("pdf.editor.render_editor.label"), &p)))

                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(6.))
                                .child(
                                    mumo_button(
                                        "pdf-retranslate",
                                        ButtonVariant::Default,
                                        ButtonSize::Sm,
                                        &p,
                                    )
                                    .disabled(working || draft || closing)
                                    .child(icon(I::ArrowsClockwise, 14.))
                                    .child(ui_text!("pdf.editor.retranslate"))
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            this.request_passage(false, window, cx)
                                        },
                                    )),
                                )
                                .when(can_alternate, |row| {
                                    row.child(
                                        mumo_button(
                                            "pdf-alternative",
                                            ButtonVariant::Secondary,
                                            ButtonSize::Sm,
                                            &p,
                                        )
                                        .disabled(working || draft || closing)
                                        .child(icon(I::Shuffle, 14.))
                                        .child(ui_text!("pdf.editor.alternative_translation"))
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.request_passage(true, window, cx)
                                            }),
                                        ),
                                    )
                                })
                                .when(self.editor.suggestion.is_some(), |row| {
                                    row.child(
                                        mumo_button(
                                            "pdf-apply-suggestion",
                                            ButtonVariant::Outline,
                                            ButtonSize::Sm,
                                            &p,
                                        )
                                        .disabled(working || draft || closing)
                                        .child(ui_text!("pdf.editor.use_translation"))
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                if let Some(text) = this.editor.suggestion.take() {
                                                    this.apply_passage(text, cx);
                                                    this.close_editor(window, cx);
                                                }
                                            }),
                                        ),
                                    )
                                }),
                        ),
                ),
        )
    }
}

fn passage(label: &'static str, text: String, palette: &ThemePalette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(passage_label(label, palette))
        .child(
            passage_box()
                .bg(rgb(palette.card.rgb()))
                .child(passage_outline(rgb(palette.input.rgb()).into()))
                .child(SelectableText::new(label, text)),
        )
}

fn passage_box() -> Div {
    div()
        .relative()
        .rounded(px(8.))
        .p(px(12.))
        .text_size(px(14.))
        .line_height(px(22.75))
}

fn passage_outline(color: Hsla) -> impl gpui_kit::IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if bounds.size.width < px(16.) || bounds.size.height < px(16.) {
                return;
            }
            let left = bounds.origin.x + px(1.);
            let top = bounds.origin.y + px(1.);
            let right = bounds.origin.x + bounds.size.width - px(1.);
            let bottom = bounds.origin.y + bounds.size.height - px(1.);
            let radius = px(7.);
            let radii = point(radius, radius);
            let mut path = PathBuilder::stroke(px(2.)).dash_array(&[px(5.), px(3.)]);
            path.move_to(point(left + radius, top));
            path.line_to(point(right - radius, top));
            path.arc_to(radii, px(0.), false, true, point(right, top + radius));
            path.line_to(point(right, bottom - radius));
            path.arc_to(radii, px(0.), false, true, point(right - radius, bottom));
            path.line_to(point(left + radius, bottom));
            path.arc_to(radii, px(0.), false, true, point(left, bottom - radius));
            path.line_to(point(left, top + radius));
            path.arc_to(radii, px(0.), false, true, point(left + radius, top));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .inset_0()
}

fn passage_label(label: &'static str, palette: &ThemePalette) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(palette.muted_foreground.rgb()))
        .child(label)
}
