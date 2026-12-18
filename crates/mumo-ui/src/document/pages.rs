use super::{DocumentView, images::Key};
use crate::components::button::ButtonLabelExt as _;
use crate::{
    assets::{PhosphorIcon as I, icon, spinning_svg},
    components::{ButtonSize, ButtonVariant, SmoothScrollExt, WheelScroll, mumo_button},
    motion::rgba_alpha,
    typography::{TextRole, TextRoleExt},
};
use gpui_kit::{
    Context, CursorStyle, Div, Focusable as _, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ObjectFit, ParentElement, ScrollEvent,
    StatefulInteractiveElement, Styled, StyledImage, Window,
    base::{ElementExt as _, Scrollbar, TestSupportExt as _},
    div, img, point,
    prelude::FluentBuilder as _,
    px, rgb, uniform_list,
};
use std::{ops::Range, rc::Rc};

const PAGE_GAP: f32 = 20.;
const COLUMN_GAP: f32 = 12.;
const PADDING: f32 = 12.;
const BOTTOM_SPACE: f32 = 64.;

pub(super) const MIN_ZOOM: f32 = 0.5;
pub(super) const MAX_ZOOM: f32 = 2.5;

struct PageDeck {
    width: f32,
    rows: Vec<Range<f32>>,
}

impl PageDeck {
    fn new(width: f32, aspect_ratios: &[f32], compare: bool) -> Self {
        let mut top = PADDING + if compare { 28. } else { 0. };
        let rows = aspect_ratios
            .iter()
            .map(|ratio| {
                let bottom = top + width * ratio;
                let row = top..bottom;
                top = bottom + PAGE_GAP;
                row
            })
            .collect();
        Self { width, rows }
    }

    fn page_at(&self, y: f32) -> usize {
        self.rows
            .partition_point(|row| row.end <= y)
            .min(self.rows.len().saturating_sub(1))
    }

    fn visible_rows(&self, top: f32, height: f32) -> Range<usize> {
        let start = self.page_at(top - height * 0.3);
        let end = self
            .rows
            .partition_point(|row| row.start < top + height * 1.3);
        start.min(end)..end
    }

    fn scroll_top(&self, page: usize) -> f32 {
        if page == 0 {
            0.
        } else {
            self.rows.get(page).map_or(0., |row| row.start - PADDING)
        }
    }
}

impl DocumentView {
    fn page_width(&self, available: f32, zoom: f32) -> f32 {
        let max = if self.compare { 1200. } else { 760. };
        let width = (available - PADDING * 2.).min(max);
        let width = if self.compare {
            (width - COLUMN_GAP) / 2.
        } else {
            width
        };
        width.max(100.) * zoom
    }

    pub(super) fn fit_page(&mut self, cx: &mut Context<Self>) {
        let Some(ratio) = self.page_aspects.get(self.page) else {
            return;
        };
        let viewport = self.scroll.bounds().size;
        let width = self.page_width(viewport.width.into(), 1.);
        let labels = if self.compare && self.page == 0 {
            28.
        } else {
            0.
        };
        let height = f32::from(viewport.height) - PADDING - BOTTOM_SPACE - labels;
        self.zoom = (height / (width * ratio)).clamp(0.01, MAX_ZOOM);
        self.jump_to = Some(self.page);
        cx.notify();
    }

    pub(super) fn zoom_offset(
        &self,
        next: f32,
        anchor: gpui_kit::Point<gpui_kit::Pixels>,
    ) -> gpui_kit::Point<gpui_kit::Pixels> {
        let available = f32::from(self.scroll.bounds().size.width);
        self.rescaled_offset(available, available, next, anchor)
    }

    fn rescaled_offset(
        &self,
        previous: f32,
        available: f32,
        next: f32,
        anchor: gpui_kit::Point<gpui_kit::Pixels>,
    ) -> gpui_kit::Point<gpui_kit::Pixels> {
        let offset = self.scroll.offset();
        let before = PageDeck::new(
            self.page_width(previous, self.zoom),
            &self.page_aspects,
            self.compare,
        );
        let after = PageDeck::new(
            self.page_width(available, next),
            &self.page_aspects,
            self.compare,
        );
        let scale = after.width / before.width;
        let y = f32::from(anchor.y - offset.y);
        let page = before.page_at(y);
        let scaled_y = match (before.rows.get(page), after.rows.get(page)) {
            (Some(before), Some(after)) => after.start + (y - before.start) * scale,
            _ => y,
        };
        point(
            anchor.x - (anchor.x - offset.x) * scale,
            anchor.y - px(scaled_y),
        )
    }

    pub(super) fn rail(&self, cx: &Context<Self>) -> Div {
        let entity = cx.weak_entity();
        div()
            .relative()
            .w(px(104.))
            .border_r_1()
            .border_color(rgb(self.palette.input.rgb()))
            .flex_shrink_0()
            .h_full()
            .py(px(12.))
            .bg(rgb(self.palette.card.rgb()))
            .child(
                uniform_list(
                    "pdf-thumbnails",
                    self.reply.pages.len(),
                    move |range: Range<usize>, w, cx| {
                        entity
                            .update(cx, |this, cx| {
                                range
                                    .map(|page| {
                                        let selected = page == this.page;
                                        let key = Key {
                                            page,
                                            width: 128,
                                            translated: false,
                                            revision: 0,
                                            thumbnail: true,
                                        };
                                        let image = this.bitmap(key, w, cx).and_then(Result::ok);
                                        let hover = rgba_alpha(this.palette.primary, 0.10);
                                        div().h(px(131.)).px(px(8.)).pb(px(8.)).child(
                                            div()
                                                .id(("thumbnail", page))
                                                .size_full()
                                                .border_1()
                                                .border_color(gpui_kit::transparent_black())
                                                .when(selected, |thumb| {
                                                    thumb
                                                        .border_color(rgb(this
                                                            .palette
                                                            .primary
                                                            .rgb()))
                                                        .bg(hover)
                                                })
                                                .hover(move |thumb| thumb.bg(hover))
                                                .rounded(px(8.))
                                                .p(px(4.))
                                                .flex()
                                                .flex_col()
                                                .items_center()
                                                .gap(px(4.))
                                                .cursor_pointer()
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .flex_1()
                                                        .min_h_0()
                                                        .overflow_hidden()
                                                        .when_some(image, |frame, image| {
                                                            frame.child(
                                                                img(image)
                                                                    .size_full()
                                                                    .object_fit(ObjectFit::Contain)
                                                                    .rounded(px(2.)),
                                                            )
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .text_role(TextRole::ControlCompact)
                                                        .text_color(rgb(this
                                                            .palette
                                                            .muted_foreground
                                                            .rgb()))
                                                        .child((page + 1).to_string()),
                                                )
                                                .on_click(cx.listener(move |this, _, w, cx| {
                                                    this.select(page, w, cx)
                                                })),
                                        )
                                    })
                                    .collect()
                            })
                            .unwrap_or_default()
                    },
                )
                .track_scroll(&self.thumbnail_scroll)
                .size_full(),
            )
            .child(WheelScroll::vertical(
                &self.thumbnail_scroll.0.borrow().base_handle,
            ))
    }

    pub(super) fn stage(
        &mut self,
        available: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let deck = Rc::new(PageDeck::new(
            self.page_width(available, self.zoom),
            &self.page_aspects,
            self.compare,
        ));
        let scroll = self.scroll.clone();
        let previous = self.stage_width.replace(available);
        if let Some(page) = self.jump_to.take() {
            scroll.set_offset(point(scroll.offset().x, px(-deck.scroll_top(page))));
        } else if let Some(previous) = previous
            && previous != available
        {
            // Preserve the visible passage when the editor changes the page width.
            scroll.set_offset(self.rescaled_offset(
                previous,
                available,
                self.zoom,
                point(px(0.), px(0.)),
            ));
        }
        let top = f32::from(-scroll.offset().y);
        let height = f32::from(scroll.bounds().size.height).max(1.);
        let height = if height <= 1. {
            f32::from(window.viewport_size().height)
        } else {
            height
        };
        let visible = deck.visible_rows(top, height);
        let view = cx.weak_entity();
        let layout = deck.clone();
        let track_scroll = scroll.clone();
        let active = self.page;
        let rendered = visible.clone();
        let row_width = if self.compare {
            deck.width * 2. + COLUMN_GAP
        } else {
            deck.width
        };
        let content_width = (row_width + PADDING * 2.).max(available);
        let content_height = deck.rows.last().map_or(0., |row| row.end + BOTTOM_SPACE);
        let mut pages = div()
            .relative()
            .w(px(content_width))
            .h(px(content_height))
            .flex_shrink_0();
        if self.compare && visible.start == 0 {
            pages = pages.child(
                div()
                    .text_role(TextRole::Label)
                    .absolute()
                    .top(px(PADDING))
                    .left(px((content_width - row_width) / 2.))
                    .flex()
                    .gap(px(COLUMN_GAP))
                    .text_color(rgb(self.palette.muted_foreground.rgb()))
                    .children(
                        [
                            ui_text!("common.source_text"),
                            ui_text!("common.translation"),
                        ]
                        .map(|label| div().w(px(deck.width)).child(label)),
                    ),
            );
        }
        let widths: Vec<_> = visible
            .clone()
            .map(|page| {
                // Bound area as well as width so an unusually tall page fits the preview cache.
                let max_width = (4_500_000. / self.page_aspects[page]).sqrt().min(3072.);
                ((deck.width * window.scale_factor() / 256.).ceil() * 256.)
                    .min(max_width)
                    .max(1.) as u32
            })
            .collect();
        self.images.keep_stage(|key| {
            visible.contains(&key.page)
                && widths[key.page - visible.start] == key.width
                && (key.translated || self.compare)
        });
        let first = deck.page_at(top);
        let mut order: Vec<_> = visible.zip(widths).collect();
        order.sort_by_key(|&(page, _)| {
            let row = &deck.rows[page];
            (
                row.end <= top || row.start >= top + height,
                page.abs_diff(first),
            )
        });
        for (page, device_width) in order {
            let width = deck.width;
            pages = pages.child(
                div()
                    .id(("pdf-page-row", page))
                    .absolute()
                    .top(px(deck.rows[page].start))
                    .left(px((content_width - row_width) / 2.))
                    .flex()
                    .gap(px(COLUMN_GAP))
                    .when(self.compare, |row| {
                        row.child(self.sheet(page, false, width, device_width, window, cx))
                    })
                    .child(self.sheet(page, true, width, device_width, window, cx)),
            );
        }
        let canvas = div()
            .id("pdf-canvas")
            .test_support()
            .smooth_scroll_both_axes(&scroll)
            .overflow_scroll()
            .size_full()
            .on_prepaint(move |bounds, window, cx| {
                let top = f32::from(-track_scroll.offset().y);
                let height = f32::from(bounds.size.height);
                let at_end = top > 0. && (track_scroll.max_offset().y - px(top)).abs() <= px(1.);
                let next_page = if at_end {
                    layout.rows.len().saturating_sub(1)
                } else {
                    layout.page_at(top + (height / 4.).min(100.))
                };
                if next_page != active || layout.visible_rows(top, height) != rendered {
                    let view = view.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if this.page != next_page {
                                this.page = next_page;
                                if !this.page_input.focus_handle(cx).is_focused(window) {
                                    this.sync_page_input(window, cx);
                                }
                            }
                            cx.notify();
                        });
                    });
                }
            })
            .when(self.hand, |b| {
                b.cursor(if self.drag.is_some() {
                    CursorStyle::ClosedHand
                } else {
                    CursorStyle::OpenHand
                })
            })
            .on_scroll(cx.listener(|this, e: &ScrollEvent, w, cx| {
                if e.modifiers.control {
                    let d: f32 = e.delta.pixel_delta(px(16.)).y.into();
                    this.change_zoom(this.zoom * (d * 0.0025).exp(), Some(e.position), cx);
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    if this.hand {
                        this.drag = Some((e.position, this.scroll.offset()));
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if let Some((start, offset)) = this.drag {
                    if e.pressed_button != Some(MouseButton::Left) {
                        this.drag = None;
                    } else {
                        this.scroll.set_offset(offset + (e.position - start));
                    }
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.drag = None;
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.drag = None;
                    cx.notify();
                }),
            )
            .on_click(cx.listener(|this, _, window, cx| this.close_editor(window, cx)))
            .child(pages);
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .relative()
            .child(canvas)
            .child(Scrollbar::vertical(&scroll))
            .child(Scrollbar::horizontal(&scroll))
    }

    fn sheet(
        &mut self,
        page: usize,
        translated: bool,
        width: f32,
        device_width: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (pw, ph) = self.pdf.page_size(page).unwrap_or((1., 1.));
        let scale = width / pw;
        let key = Key {
            page,
            width: device_width,
            translated,
            revision: if translated { self.revision[page] } else { 0 },
            thumbnail: false,
        };
        let image = self.bitmap(key, w, cx);
        let interactive = translated && !self.hand && matches!(image, Some(Ok(_)));
        let mut body = div()
            .w(px(width))
            .h(px(ph * scale))
            .relative()
            .bg(rgb(self.palette.card.rgb()))
            .text_color(rgb(self.palette.card_foreground.rgb()))
            .rounded(px(4.))
            .shadow_sm()
            .overflow_hidden()
            .flex_shrink_0();
        match image {
            Some(Ok(image)) => {
                body = body.child(img(image).size_full());
            }
            Some(Err(_)) => {
                body = body.child(
                    div().p_3().child(
                        mumo_button(
                            ("pdf-retry-render", page * 2 + usize::from(translated)),
                            ButtonVariant::Outline,
                            ButtonSize::Sm,
                            &self.palette,
                        )
                        .text_label(ui_text!("common.retry"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.images.retry(key);
                            cx.notify();
                        })),
                    ),
                );
            }
            None => {
                let color = rgb(self.palette.muted_foreground.rgb());
                let spinner = if cx.reduce_motion() {
                    icon(I::CircleNotch, 22.).into_any_element()
                } else {
                    spinning_svg("circle-notch", 22., 900, color.into()).into_any_element()
                };
                body = body.child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .text_color(color)
                        .text_center()
                        .child(spinner)
                        .child(ui_text!("pdf.rendering_page")),
                );
            }
        }
        if interactive {
            for (index, block) in self.reply.pages[page]
                .blocks
                .iter()
                .enumerate()
                .filter(|(_, b)| !b.fixed)
            {
                let Some(r) = self.pdf.display_rect(page, block.bounds) else {
                    continue;
                };
                let border = rgb(self.palette.primary.rgb());
                let hover = rgba_alpha(self.palette.primary, 0.10);
                let block_id = ((page + index) * (page + index + 1)) / 2 + index;
                body = body.child(
                    div()
                        .id(("pdf-block", block_id))
                        .test_support()
                        .absolute()
                        .left(px(r.x * scale))
                        .top(px(r.y * scale))
                        .w(px(r.width * scale))
                        .h(px(r.height * scale))
                        .cursor_pointer()
                        .rounded(px(2.))
                        .when(self.editor.selected == Some((page, index)), |b| {
                            b.border_2().border_color(border)
                        })
                        .hover(move |b| b.bg(hover).border_1().border_color(border))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.select_passage(page, index, w, cx);
                        })),
                );
            }
        }
        body
    }
}
