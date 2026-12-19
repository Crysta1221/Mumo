use super::Workspace;
use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, button::ButtonLabelExt as _, mumo_button, mumo_segmented,
    },
    typography::{TextRole, TextRoleExt},
};
use gpui_kit::{
    ClipboardItem, Context, Div, IntoElement, ListAlignment, ListState, ParentElement, Styled,
    Window,
    base::{
        ElementExt as _, SelectableText, TextSelection, TextSelectionLayer, TextSelectionScopeId,
    },
    div, list,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::theme::ThemePalette;
use similar::TextDiff;
use std::{sync::Arc, time::Duration};

type Row = (Option<usize>, Option<usize>);
struct Lines {
    source: Vec<String>,
    target: Vec<String>,
    rows: Vec<Row>,
}

impl Lines {
    fn new(source: &str, target: &str) -> Self {
        let mut rows = Vec::new();
        let source = source.replace("\r\n", "\n").replace('\r', "\n");
        let target = target.replace("\r\n", "\n").replace('\r', "\n");
        let diff = TextDiff::configure()
            .timeout(Duration::from_millis(150))
            .diff_lines(&source, &target);
        for op in diff.ops() {
            let mut old = op.old_range();
            let mut new = op.new_range();
            for _ in 0..old.len().max(new.len()) {
                rows.push((old.next(), new.next()));
            }
        }
        let lines = |s: &str| s.split_terminator('\n').map(str::to_owned).collect();
        Self {
            source: lines(&source),
            target: lines(&target),
            rows,
        }
    }
}

pub(super) struct TextView {
    name: String,
    body: String,
    lines: Arc<Lines>,
    compare: bool,
    selection_scope: TextSelectionScopeId,
    diff_scroll: ListState,
    single_scroll: ListState,
}

fn cell(lines: &[String], index: Option<usize>, original: bool, p: &ThemePalette) -> Div {
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .min_h(px(21.))
        .pr(px(10.))
        .when(original, |d| {
            d.border_r_1().border_color(rgb(p.border.rgb()))
        })
        .when_some(index, |d, i| {
            // Keep each column contiguous in selection order, outside the line-number gutter.
            let column = if original {
                "source-line"
            } else {
                "target-line"
            };
            let order = if original {
                i as u64
            } else {
                (1_u64 << 32) + i as u64
            };
            d.child(
                div()
                    .w(px(68.))
                    .flex_shrink_0()
                    .text_right()
                    .pr(px(12.))
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child((i + 1).to_string()),
            )
            .child(
                div().flex_1().min_w_0().child(
                    SelectableText::new((column, i), lines[i].clone()).document_order(order),
                ),
            )
        })
}

impl Workspace {
    pub(super) fn open_text_view(
        &self,
        name: String,
        source: String,
        body: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = self.session_request;
        cx.spawn_in(window, async move |this, cx| {
            let (lines, body) = cx
                .background_executor()
                .spawn(async move { (Lines::new(&source, &body), body) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.session_request != request
                    || this.open_document.is_some()
                    || this.open_text.is_some()
                {
                    return;
                }
                let selection_scope = TextSelectionScopeId::new();
                TextSelection::activate_scope(selection_scope, window, cx);
                this.open_text = Some(TextView {
                    selection_scope,
                    name,
                    body,
                    compare: true,
                    diff_scroll: ListState::new(lines.rows.len(), ListAlignment::Top, px(300.)),
                    single_scroll: ListState::new(lines.target.len(), ListAlignment::Top, px(300.)),
                    lines: Arc::new(lines),
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn text_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let view = self.open_text.as_ref()?;
        let p = self.palette;
        let compare = view.compare;
        let lines = view.lines.clone();
        let scroll = if compare {
            &view.diff_scroll
        } else {
            &view.single_scroll
        };
        let selected = TextSelection::has_selection(window, cx);
        let toolbar = div()
            .keep_text_selection("text-view-selection")
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .p(px(10.))
            .bg(rgb(p.card.rgb()))
            .child(
                mumo_button("text-back", ButtonVariant::Ghost, ButtonSize::Sm, &p)
                    .child(icon(I::ArrowLeft, 16.))
                    .text_label(ui_text!("common.back"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_open_document(window, cx);
                        this.composer.update(cx, |c, cx| c.focus(window, cx));
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_role(TextRole::InteractiveItem)
                    .child(view.name.clone()),
            )
            .child(
                mumo_segmented(
                    "text-mode",
                    [
                        ui_text!("workspace.attachment.diff"),
                        ui_text!("workspace.attachment.single"),
                    ],
                    usize::from(!compare),
                    &p,
                )
                .icons([I::Columns, I::FileText])
                .primary()
                .on_select(cx.listener(|this, &v, window, cx| {
                    if let Some(view) = &mut this.open_text {
                        TextSelection::clear(window, cx);
                        view.compare = v == 0;
                        cx.notify();
                    }
                })),
            )
            .child(
                mumo_button("text-copy", ButtonVariant::Outline, ButtonSize::Sm, &p)
                    .child(icon(I::Copy, 16.))
                    .text_label(if selected {
                        ui_text!("workspace.attachment.copy_selection")
                    } else {
                        ui_text!("workspace.attachment.copy")
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(view) = &this.open_text {
                            let text = if selected {
                                TextSelection::selected_text(window, cx)
                            } else {
                                view.body.clone()
                            };
                            if !text.is_empty() {
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                            }
                        }
                    })),
            );
        let heading = |s: &'static str| div().flex_1().pl(px(16.)).py(px(6.)).child(s);
        let mono = if cfg!(windows) {
            "Consolas"
        } else if cfg!(target_os = "macos") {
            "Menlo"
        } else {
            "DejaVu Sans Mono"
        };
        Some(
            div()
                .size_full()
                .flex()
                .flex_col()
                .bg(rgb(p.content.rgb()))
                .text_color(rgb(p.foreground.rgb()))
                // Handle selection inside the modal before it stops pointer events.
                .child(TextSelectionLayer)
                .child(toolbar)
                .child(
                    div()
                        .flex()
                        .text_role(TextRole::Label)
                        .text_color(rgb(p.muted_foreground.rgb()))
                        .bg(rgb(p.muted.rgb()))
                        .when(compare, |d| {
                            d.child(heading(ui_text!("workspace.attachment.source")))
                        })
                        .child(heading(ui_text!("workspace.attachment.translated"))),
                )
                .child(
                    list(scroll.clone(), move |i, _, _| {
                        let (left, right) = if compare {
                            lines.rows[i]
                        } else {
                            (None, Some(i))
                        };
                        div()
                            .flex()
                            .w_full()
                            .font_family(mono)
                            .text_role(TextRole::UiBody)
                            .when(compare, |d| d.child(cell(&lines.source, left, true, &p)))
                            .child(cell(&lines.target, right, false, &p))
                            .into_any_element()
                    })
                    .flex_1()
                    .min_h_0(),
                )
                .text_selection_scope(view.selection_scope)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests;
