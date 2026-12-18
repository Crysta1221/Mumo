mod editor;
mod export;
mod images;
mod pages;

use crate::components::button::ButtonLabelExt as _;
use std::{sync::Arc, time::Duration};

use gpui_kit::{
    AppContext, Context, Entity, EventEmitter, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, Render, ScrollHandle, Styled, Subscription, TextAlign,
    UniformListScrollHandle, Window, WindowAppearance,
    base::{
        Button,
        input::{InputBase, InputEvent, InputState},
    },
    div, point,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    document::{DocumentReply, PdfDocument},
    storage::Mode,
    theme::{ColorScheme, ThemePalette, mode_palette},
};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, ToastMessage, ToastTone, mumo_button, mumo_segmented, mumo_toast,
    },
    motion::rgba_alpha,
    typography::{TextRole, TextRoleExt},
};
use editor::PassageEditor;
use images::Images;
pub(crate) use images::bitmap_image;
use pages::{MAX_ZOOM, MIN_ZOOM};

const EDITOR_DRAWER_BREAKPOINT: f32 = 740.;
const EDITOR_HEIGHT: f32 = 0.48;

fn drawer_width(width: f32) -> f32 {
    if width >= 1024. { 384. } else { 320. }
}

pub enum DocumentEvent {
    Changed(DocumentReply),
    Close,
}

#[derive(Clone)]
pub(crate) enum HistorySave {
    Saving,
    Failed(String),
}

pub struct DocumentView {
    pdf: Arc<PdfDocument>,
    reply: DocumentReply,
    runtime: Handle,
    page: usize,
    page_input: Entity<InputState>,
    _page_events: Subscription,
    page_aspects: Vec<f32>,
    jump_to: Option<usize>,
    focus: FocusHandle,
    zoom: f32,
    stage_width: Option<f32>,
    compare: bool,
    thumbs: bool,
    hand: bool,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
    scroll: ScrollHandle,
    thumbnail_scroll: UniformListScrollHandle,
    filename: String,
    palette: ThemePalette,
    editor: PassageEditor,
    revision: Vec<u64>,
    images: Images,
    toast: Option<ToastMessage>,
    toast_seq: u64,
    history_save: Option<HistorySave>,
    history_error_toast: Option<u64>,
    save: Option<CancellationToken>,
    save_progress: Option<(usize, usize)>,
}

impl EventEmitter<DocumentEvent> for DocumentView {}

impl Drop for DocumentView {
    fn drop(&mut self) {
        if let Some(t) = &self.save {
            t.cancel();
        }
    }
}

impl DocumentView {
    pub fn new(
        pdf: Arc<PdfDocument>,
        reply: DocumentReply,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = PassageEditor::new(window, cx);
        let page_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).default_value("1");
            input.set_text_align(TextAlign::Center, cx);
            input
        });
        let page_events = cx.subscribe_in(
            &page_input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Focus => input.update(cx, |input, cx| input.select_all(window, cx)),
                InputEvent::PressEnter { .. } if !input.read(cx).is_composing() => {
                    let normalized: String = input
                        .read(cx)
                        .value()
                        .trim()
                        .chars()
                        .map(|ch| {
                            if ('０'..='９').contains(&ch) {
                                char::from_u32(ch as u32 - '０' as u32 + '0' as u32).unwrap_or(ch)
                            } else {
                                ch
                            }
                        })
                        .collect();
                    if let Ok(number) = normalized.parse::<usize>()
                        && let Some(index) = number.checked_sub(1)
                    {
                        this.select(index, window, cx);
                    }
                    this.sync_page_input(window, cx);
                    this.focus.focus(window, cx);
                }
                InputEvent::Blur => this.sync_page_input(window, cx),
                _ => {}
            },
        );
        let size = reply.pages.len();
        let page_aspects = (0..size)
            .map(|page| {
                pdf.page_size(page)
                    .filter(|&(width, height)| width > 0. && height > 0.)
                    .map_or(1., |(width, height)| height / width)
            })
            .collect();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        Self {
            pdf,
            reply,
            runtime,
            page: 0,
            page_input,
            _page_events: page_events,
            page_aspects,
            jump_to: None,
            focus,
            zoom: 1.,
            stage_width: None,
            compare: true,
            thumbs: true,
            hand: false,
            drag: None,
            filename: ui_text!("pdf.translated_document").into(),
            palette: mode_palette(
                Mode::Translate,
                if dark {
                    ColorScheme::Dark
                } else {
                    ColorScheme::Light
                },
            ),
            scroll: ScrollHandle::new(),
            thumbnail_scroll: UniformListScrollHandle::new(),
            editor,
            revision: vec![0; size],
            images: Images::default(),
            toast: None,
            toast_seq: 0,
            history_save: None,
            history_error_toast: None,
            save: None,
            save_progress: None,
        }
    }

    pub fn set_filename(&mut self, name: String, cx: &mut Context<Self>) {
        self.filename = name;
        cx.notify();
    }
    pub(crate) fn show_toast(&mut self, text: String, tone: ToastTone, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let id = self.toast_seq;
        self.toast = Some(ToastMessage {
            id,
            tone,
            text,
            title: None,
        });
        let duration = Duration::from_millis(if tone == ToastTone::Error { 6000 } else { 4500 });
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(duration).await;
            let _ = view.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|toast| toast.id == id) {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn set_history_save(&mut self, state: Option<HistorySave>, cx: &mut Context<Self>) {
        if let Some(id) = self.history_error_toast.take()
            && self.toast.as_ref().is_some_and(|toast| toast.id == id)
        {
            self.toast = None;
        }
        if let Some(HistorySave::Failed(error)) = &state {
            self.show_toast(error.clone(), ToastTone::Error, cx);
            self.history_error_toast = Some(self.toast_seq);
        }
        self.history_save = state;
        cx.notify();
    }

    pub fn set_palette(&mut self, palette: ThemePalette, cx: &mut Context<Self>) {
        self.palette = palette;
        cx.notify();
    }

    pub fn clear_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.images.clear_all(window, cx);
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.reply.pages.len() {
            return;
        }
        self.close_editor(window, cx);
        self.page = index;
        self.sync_page_input(window, cx);
        self.jump_to = Some(index);
        self.drag = None;
        window.refresh();
        cx.notify();
    }

    fn sync_page_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        let value = (self.page + 1).to_string();
        if self.page_input.read(cx).value().as_str() != value {
            self.page_input
                .update(cx, |input, cx| input.set_value(value, window, cx));
        }
    }

    fn change_zoom(&mut self, zoom: f32, anchor: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let next = zoom.clamp(self.zoom.min(MIN_ZOOM), MAX_ZOOM);
        if next == self.zoom {
            return;
        }
        let bounds = self.scroll.bounds();
        let anchor = anchor
            .map(|p| p - bounds.origin)
            .unwrap_or_else(|| point(bounds.size.width / 2., bounds.size.height / 2.));
        self.scroll.set_offset(self.zoom_offset(next, anchor));
        self.zoom = next;
        cx.notify();
    }

    fn tool(&self, id: &'static str, symbol: I, selected: bool, compact: bool) -> Button {
        let palette = &self.palette;
        mumo_button(id, ButtonVariant::Ghost, ButtonSize::IconSm, palette)
            .when(compact, |button| button.w(px(24.)))
            .when(selected, |button| {
                button
                    .bg(rgba_alpha(palette.primary, 0.20))
                    .text_color(rgb(palette.primary.rgb()))
            })
            .child(icon(symbol, 16.))
    }
}

impl Render for DocumentView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let width: f32 = window.viewport_size().width.into();
        let rail = self.thumbs && width >= 640.;
        let view_mode = mumo_segmented(
            "pdf-view-mode",
            [
                ui_text!("pdf.compare_translation"),
                ui_text!("pdf.translation_only_view"),
            ],
            usize::from(!self.compare),
            &p,
        )
        .icons([I::Columns, I::FileText])
        .primary()
        .on_select(cx.listener(|this, &value, _, cx| {
            this.compare = value == 0;
            this.jump_to = Some(this.page);
            cx.notify();
        }));
        let toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(12.))
            .gap_y(px(8.))
            .p(px(10.))
            .bg(rgb(p.card.rgb()))
            .border_b_1()
            .border_color(rgb(p.input.rgb()))
            .child(
                mumo_button("back", ButtonVariant::Ghost, ButtonSize::Sm, &p)
                    .child(icon(I::ArrowLeft, 16.))
                    .text_label(ui_text!("common.back"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(DocumentEvent::Close))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(112.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_role(TextRole::InteractiveItem)
                            .truncate()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(self.filename.clone()),
                    )
                    .child(
                        div()
                            .text_role(TextRole::Label)
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .truncate()
                            .child(if matches!(self.history_save, Some(HistorySave::Saving)) {
                                ui_text!("pdf.history_saving").to_owned()
                            } else {
                                self.reply.target.clone()
                            }),
                    ),
            )
            .when(
                matches!(self.history_save, Some(HistorySave::Failed(_))),
                |toolbar| {
                    toolbar.child(
                        mumo_button(
                            "pdf-history-retry",
                            ButtonVariant::Outline,
                            ButtonSize::Sm,
                            &p,
                        )
                        .text_label(ui_text!("pdf.history_retry"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.emit(DocumentEvent::Changed(this.reply.clone()));
                        })),
                    )
                },
            )
            .child(view_mode)
            .child(
                mumo_button("export", ButtonVariant::Default, ButtonSize::Sm, &p)
                    .child(icon(I::DownloadSimple, 16.))
                    .text_label(match self.save_progress {
                        Some((done, total)) => {
                            ui_fmt!("pdf.export.progress", done = done, total = total)
                        }
                        None if self.save.is_some() => ui_text!("pdf.exporting").into(),
                        None => ui_text!("pdf.export").into(),
                    })
                    .disabled(self.save.is_some())
                    .on_click(cx.listener(|this, _, w, cx| this.save(w, cx))),
            );
        let rail_width = if rail { 104. } else { 0. };
        let editing = self.editor.selected.is_some();
        let drawer = if editing && width >= EDITOR_DRAWER_BREAKPOINT {
            drawer_width(width)
        } else {
            0.
        };
        let available = width - rail_width - drawer;
        let compact = available < 400.;
        let page_count = self.reply.pages.len();
        let number_width = (page_count.to_string().len() as f32 * 8. + 16.).max(44.);
        let tool_group = || {
            div()
                .flex()
                .items_center()
                .border_l_1()
                .border_color(rgb(p.border.rgb()))
                .when(!compact, |group| group.pl(px(4.)))
        };
        let navigation = div()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(4.))
            .when(compact, |bar| bar.px(px(2.)))
            .rounded_full()
            .border_1()
            .border_color(rgb(p.border.rgb()))
            .shadow_lg()
            .bg(rgb(p.card.rgb()))
            .child(
                div()
                    .text_role(TextRole::Control)
                    .flex()
                    .items_center()
                    .gap(px(if compact { 4. } else { 6. }))
                    .px(px(if compact { 2. } else { 8. }))
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(
                        InputBase::new("pdf-page-input")
                            .text_role(TextRole::Control)
                            .semantic_owner(self.page_input.entity_id())
                            .accessibility_label(ui_text!("pdf.page_number"))
                            .w(px(number_width))
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(p.input.rgb()))
                            .bg(rgba_alpha(p.input, 0.30))
                            .px(px(4.))
                            .text_color(rgb(p.foreground.rgb()))
                            .child(self.page_input.clone()),
                    )
                    .child("/")
                    .child(
                        div()
                            .w(px(number_width))
                            .text_center()
                            .child(page_count.to_string()),
                    ),
            )
            .child(
                tool_group()
                    .when(!compact, |group| group.pl(px(6.)))
                    .child(
                        self.tool("zoom-out", I::Minus, false, compact)
                            .accessibility_label(ui_text!("pdf.zoom_out"))
                            .disabled(self.zoom <= MIN_ZOOM)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change_zoom(this.zoom - 0.25, None, cx);
                            })),
                    )
                    .child(
                        mumo_button("fit", ButtonVariant::Ghost, ButtonSize::Sm, &p)
                            .min_w(px(if compact { 44. } else { 52. }))
                            .px(px(6.))
                            .accessibility_label(ui_text!("pdf.zoom_reset"))
                            .child(format!("{}%", (self.zoom * 100.).round() as u32))
                            .on_click(cx.listener(|this, _, _, cx| this.change_zoom(1., None, cx))),
                    )
                    .child(
                        self.tool("zoom-in", I::Plus, false, compact)
                            .accessibility_label(ui_text!("pdf.zoom_in"))
                            .disabled(self.zoom >= MAX_ZOOM)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change_zoom(this.zoom + 0.25, None, cx);
                            })),
                    ),
            )
            .child(
                tool_group()
                    .when(!compact, |group| group.ml(px(4.)))
                    .child(
                        self.tool("fit-page", I::FrameCorners, false, compact)
                            .accessibility_label(ui_text!("pdf.fit_page"))
                            .on_click(cx.listener(|this, _, _, cx| this.fit_page(cx))),
                    )
                    .when(width >= 640., |tools| {
                        tools.child(
                            self.tool("toggle-thumbs", I::SidebarSimple, rail, compact)
                                .accessibility_label(ui_text!("pdf.page_list"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.thumbs = !this.thumbs;
                                    this.jump_to = Some(this.page);
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        self.tool(
                            "hand",
                            if self.hand { I::HandPalm } else { I::Cursor },
                            self.hand,
                            compact,
                        )
                        .accessibility_label(if self.hand {
                            ui_text!("pdf.normal_tool")
                        } else {
                            ui_text!("pdf.pan_tool")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.hand = !this.hand;
                            cx.notify();
                        })),
                    ),
            );
        let stage = self.stage(available, window, cx);
        let workspace = div()
            .absolute()
            .inset_0()
            .right(px(drawer))
            .when(editing && drawer == 0., |area| {
                area.bottom(gpui_kit::relative(EDITOR_HEIGHT))
            })
            .flex()
            .when(rail, |row| row.child(self.rail(cx)))
            .child(stage)
            .child(
                div()
                    .absolute()
                    .bottom(px(12.))
                    .left(px(rail_width))
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(navigation),
            );
        let viewer = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(workspace)
            .children(self.render_editor(width, window, cx))
            .child(
                div().absolute().inset_0().left(px(rail_width)).child(
                    mumo_toast("pdf-export-toast", self.toast.clone(), &p)
                        .bottom_offset(64.)
                        .on_dismiss(cx.listener(|this, _, _, cx| {
                            this.toast = None;
                            cx.notify();
                        })),
                ),
            );
        div()
            .text_role(TextRole::UiBody)
            .id("document-view")
            .relative()
            .track_focus(&self.focus)
            .on_key_down(
                cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if event.keystroke.key != "escape" {
                        return;
                    }
                    if this.editor.input.read(cx).is_composing()
                        || this.page_input.read(cx).is_composing()
                    {
                        cx.stop_propagation();
                        return;
                    }
                    if this.save_progress.is_some() {
                        this.cancel_export(cx);
                    } else if this.editor.draft {
                        this.finish_draft(window, cx);
                    } else if this.editor.selected.is_some() {
                        this.close_editor(window, cx);
                    } else {
                        cx.emit(DocumentEvent::Close);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(p.content.rgb()))
            .text_color(rgb(p.foreground.rgb()))
            .child(toolbar)
            .child(viewer)
            .children(self.export_dialog(cx))
    }
}
