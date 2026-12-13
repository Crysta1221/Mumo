use crate::components::SmoothScrollExt;
use std::{cell::Cell, rc::Rc};

use crate::{components::MumoPopover, titlebar::overlay_bounds};

use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, AvailableSpace, Bounds, ElementId, Entity,
    EventEmitter, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Pixels, Render, RenderOnce, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window,
    base::{
        PopoverState, Scrollbar,
        input::{Input, InputEvent, InputState},
    },
    canvas, div, img, point,
    prelude::FluentBuilder as _,
    px, rgb, size,
};
use mumo_core::theme::{Oklch, ThemePalette};

use crate::{
    assets::{PhosphorIcon as I, color_logo_image, flag_image, icon, mono_logo_svg},
    motion::{hover_bg, rgba_alpha},
};

const LIST_HEIGHT: f32 = 288.;
const ROW_HEIGHT: f32 = 36.;
const SEARCH_HEIGHT: f32 = 47.;
const FOOTER_HEIGHT: f32 = 45.;
const SURFACE_PADDING: f32 = 14.;
const POPOVER_GAP: Pixels = px(8.);

#[derive(Clone, Debug, PartialEq)]
pub enum PopoverLeading {
    Flag(String),
    ColorLogo(String),
    MonoLogo(&'static str),
    Icon(PhosphorIconLead),
    Custom(SharedString),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhosphorIconLead(pub I);

#[derive(Clone, Debug, PartialEq)]
pub struct PopoverItem {
    pub id: String,
    pub label: String,
    pub group: Option<String>,
    pub keywords: String,
    pub leading: Option<PopoverLeading>,
    pub trailing_badge: Option<String>,
}

impl PopoverItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            group: None,
            keywords: String::new(),
            leading: None,
            trailing_badge: None,
        }
    }

    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    pub fn with_flag(mut self, flag_code: impl Into<String>) -> Self {
        self.leading = Some(PopoverLeading::Flag(flag_code.into()));
        self
    }

    pub fn with_leading(mut self, leading: PopoverLeading) -> Self {
        self.leading = Some(leading);
        self
    }

    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.trailing_badge = Some(badge.into());
        self
    }
}

pub enum ListPopoverSelected {
    Item(String),
    Footer,
}

pub struct ListPopoverList {
    searchable: bool,
    hide_search_when_empty: bool,
    fixed_list_height: Option<f32>,
    width: f32,
    match_trigger_width: bool,
    available_height: Option<Pixels>,
    empty_label: SharedString,
    search: Entity<InputState>,
    list_focus: FocusHandle,
    items: Rc<[PopoverItem]>,
    visible: VisibleItems,
    selected_id: Option<String>,
    highlighted: usize,
    key_nav_active: bool,
    footer_label: Option<String>,
    footer_icon: Option<I>,
    palette: Option<ThemePalette>,
    scroll: ScrollHandle,
    popover: Option<gpui_kit::WeakEntity<PopoverState>>,
    _sub: Subscription,
}

impl EventEmitter<ListPopoverSelected> for ListPopoverList {}

impl ListPopoverList {
    pub fn new(
        title: impl Into<String>,
        searchable: bool,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self {
        let title = title.into();
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(ui_fmt!("components.new.search", title = title))
        });
        let list_focus = cx.focus_handle();
        let sub = cx.subscribe_in(
            &search,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = state.read(cx).value().trim().to_lowercase();
                    this.visible = VisibleItems::new(&this.items, &query);
                    this.highlighted = 0;
                    this.key_nav_active = !this.visible.rows.is_empty();
                    this.scroll.set_offset(point(px(0.), px(0.)));
                    cx.notify();
                }
                InputEvent::PressEnter { .. }
                    if this.key_nav_active && !state.read(cx).is_composing() =>
                {
                    if let Some(id) = this.highlighted_item().map(|item| item.id.clone()) {
                        this.pick(id, window, cx);
                    }
                }
                _ => {}
            },
        );
        Self {
            searchable,
            hide_search_when_empty: false,
            fixed_list_height: None,
            width: 256.,
            match_trigger_width: false,
            available_height: None,
            empty_label: ui_text!("common.no_results").into(),
            search,
            list_focus,
            items: Rc::from([]),
            visible: VisibleItems::default(),
            selected_id: None,
            highlighted: 0,
            key_nav_active: false,
            footer_label: None,
            footer_icon: None,
            palette: None,
            scroll: ScrollHandle::new(),
            popover: None,
            _sub: sub,
        }
    }

    pub fn set_search_title(
        &mut self,
        title: &str,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.search.update(cx, |input, cx| {
            input.set_placeholder(
                ui_fmt!("components.new.search", title = title),
                window,
                cx,
            );
        });
    }

    pub fn set_hide_search_when_empty(&mut self, hide: bool) {
        self.hide_search_when_empty = hide;
    }

    pub fn set_fixed_list_height(&mut self, height_px: Option<f32>) {
        self.fixed_list_height = height_px;
    }

    pub fn match_trigger_width(&mut self) {
        self.match_trigger_width = true;
    }

    pub fn set_width(&mut self, width: f32) {
        self.width = width;
    }

    pub fn set_empty_label(&mut self, label: impl Into<SharedString>) {
        self.empty_label = label.into();
    }

    pub fn set_footer_icon(&mut self, glyph: Option<I>) {
        self.footer_icon = glyph;
    }

    pub fn sync(
        &mut self,
        items: Vec<PopoverItem>,
        selected_id: Option<String>,
        footer_label: Option<String>,
        palette: ThemePalette,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let same_items = self.items.as_ref() == items.as_slice();
        if same_items
            && self.selected_id == selected_id
            && self.footer_label == footer_label
            && self.palette == Some(palette)
        {
            return;
        }
        let highlighted = if self.key_nav_active {
            self.highlighted_item().map(|item| item.id.clone())
        } else {
            selected_id.clone()
        };
        if !same_items {
            self.items = items.into();
            let query = self.search.read(cx).value().trim().to_lowercase();
            self.visible = VisibleItems::new(&self.items, &query);
        }
        self.selected_id = selected_id;
        self.footer_label = footer_label;
        self.palette = Some(palette);
        self.highlighted = highlighted
            .and_then(|id| self.visible.position(&self.items, &id))
            .unwrap_or(0);
        cx.notify();
    }

    fn bind_popover(&mut self, popover: gpui_kit::WeakEntity<PopoverState>) {
        self.popover = Some(popover);
    }

    pub fn reset_search(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.visible = VisibleItems::new(&self.items, "");
        let selected = self.selected_row();
        self.highlighted = selected.unwrap_or(0);
        self.key_nav_active = !self.show_search() && selected.is_some();
        self.scroll.set_offset(point(px(0.), px(0.)));
        if self.key_nav_active {
            self.scroll_to_highlight();
        }
        cx.notify();
    }

    fn selected_row(&self) -> Option<usize> {
        self.selected_id
            .as_deref()
            .and_then(|id| self.visible.position(&self.items, id))
    }

    fn scroll_to_highlight(&self) {
        let Some(row) = self.visible.rows.get(self.highlighted) else {
            return;
        };
        let viewport = self.scroll.bounds().size.height.max(px(ROW_HEIGHT));
        let offset = -self.scroll.offset().y;
        let visible_start = px(if self.highlighted == 0 {
            row.top
        } else {
            row.top + row.header
        });
        let visible_end = px(row.bottom());
        let target = offset.clamp(
            (visible_end - viewport).max(px(0.)).min(visible_start),
            visible_start,
        );
        self.scroll.set_offset(point(px(0.), -target));
    }

    fn highlighted_item(&self) -> Option<&PopoverItem> {
        self.visible
            .rows
            .get(self.highlighted)
            .map(|row| &self.items[row.index])
    }

    fn show_search(&self) -> bool {
        self.searchable && !(self.hide_search_when_empty && self.items.is_empty())
    }

    fn chrome_height(&self) -> f32 {
        SURFACE_PADDING
            + if self.show_search() {
                SEARCH_HEIGHT
            } else {
                0.
            }
            + if self.footer_label.is_some() {
                FOOTER_HEIGHT
            } else {
                0.
            }
    }

    /// Intrinsic surface height for popovers presented in a detached native window.
    pub fn preferred_height(&self) -> Pixels {
        let list_height = self
            .fixed_list_height
            .unwrap_or_else(|| rows_height(self.items.iter()).min(LIST_HEIGHT));
        px(self.chrome_height() + list_height)
    }

    pub fn focus_handle(&self, cx: &App) -> Option<gpui_kit::FocusHandle> {
        if self.show_search() {
            Some(self.search.focus_handle(cx))
        } else {
            Some(self.list_focus.clone())
        }
    }

    fn pick(&self, id: String, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        if let Some(popover) = self.popover.as_ref().and_then(|weak| weak.upgrade()) {
            popover.update(cx, |popover, cx| popover.dismiss(window, cx));
        }
        cx.emit(ListPopoverSelected::Item(id));
    }

    fn trigger_footer(&self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        if let Some(popover) = self.popover.as_ref().and_then(|weak| weak.upgrade()) {
            popover.update(cx, |popover, cx| popover.dismiss(window, cx));
        }
        cx.emit(ListPopoverSelected::Footer);
    }
}

impl Render for ListPopoverList {
    fn render(&mut self, _: &mut Window, cx: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        let Some(palette) = self.palette else {
            return div().into_any_element();
        };
        let dark = Oklch::from_color(palette.background).l < 0.5;
        let show_search = self.show_search();
        let highlighted = self.highlighted;
        let key_nav = self.key_nav_active;
        let selected_id = self.selected_id.clone();
        let hover = hover_bg(&palette);
        let border = rgba_alpha(palette.foreground, if dark { 0.10 } else { 0.05 });
        let fg: Hsla = rgb(palette.foreground.rgb()).into();
        let accent_bg: Hsla = rgb(palette.accent.rgb()).into();
        let accent_fg: Hsla = rgb(palette.accent_foreground.rgb()).into();
        let ring_color: Hsla = rgb(palette.ring.rgb()).into();
        let scroll = self.scroll.clone();

        let max_list_h = self.fixed_list_height.unwrap_or(LIST_HEIGHT).min(
            self.available_height.map_or(f32::INFINITY, |height| {
                (f32::from(height) - self.chrome_height()).max(ROW_HEIGHT)
            }),
        );
        let has_overflow = self.visible.height > max_list_h;
        let mut rows = div()
            .id("list-popover-scroll")
            .max_h(px(max_list_h))
            .when(self.fixed_list_height.is_some(), |list| {
                list.h(px(max_list_h))
            })
            .overflow_y_scroll()
            .smooth_scroll(&scroll)
            .flex()
            .flex_col()
            .when(has_overflow, |list| list.pr(px(10.)))
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                if this.key_nav_active {
                    this.key_nav_active = false;
                    cx.notify();
                }
            }));

        if self.visible.rows.is_empty() {
            let empty_msg = if self.items.is_empty() {
                self.empty_label.clone()
            } else {
                SharedString::from(ui_text!("common.no_results"))
            };
            rows = rows.child(
                div()
                    .px(px(12.))
                    .py(px(16.))
                    .text_center()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(palette.muted_foreground.rgb()))
                    .child(empty_msg),
            );
        } else {
            let items = self.items.clone();
            let visible = self.visible.clone();
            let view = cx.entity().downgrade();
            let height = px(visible.height);
            rows = rows.child(
                canvas(
                    move |bounds, window, cx| {
                        let clip = window.content_mask().bounds;
                        let top = f32::from(clip.top() - bounds.top());
                        let bottom = f32::from(clip.bottom() - bounds.top());
                        let first = visible.rows.partition_point(|row| row.bottom() <= top);
                        let end = visible.rows.partition_point(|row| row.top < bottom);
                        let mut mounted = Vec::with_capacity(end.saturating_sub(first));
                        for index in first..end {
                            let row = &visible.rows[index];
                            let item = &items[row.index];
                            let id = item.id.clone();
                            let is_selected = selected_id.as_deref() == Some(id.as_str());
                            let is_key_row = key_nav && index == highlighted;
                            let view = view.clone();
                            let mut element = div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .when(row.header > 0., |col| {
                                    col.child(
                                        div()
                                            .h(px(row.header))
                                            .flex_shrink_0()
                                            .px(px(12.))
                                            .pt(px(row.header - 18.))
                                            .text_size(px(12.))
                                            .line_height(px(16.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(palette.muted_foreground.rgb()))
                                            .child(item.group.clone().unwrap_or_default()),
                                    )
                                })
                                .child(
                                    div()
                                        .id(SharedString::from(format!("popover-item-{}", item.id)))
                                        .relative()
                                        .flex()
                                        .flex_shrink_0()
                                        .items_center()
                                        .gap(px(10.))
                                        .h(px(ROW_HEIGHT))
                                        .px(px(14.))
                                        .rounded_full()
                                        .cursor_pointer()
                                        .text_size(px(14.))
                                        .when(is_selected, |row| {
                                            row.bg(accent_bg)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(accent_fg)
                                        })
                                        .when(!is_selected, |row| {
                                            row.text_color(rgb(palette.popover_foreground.rgb()))
                                                .hover(move |s| s.bg(hover).text_color(fg))
                                        })
                                        .when(is_key_row, |row| {
                                            row.child(
                                                div()
                                                    .absolute()
                                                    .inset_0()
                                                    .rounded_full()
                                                    .border_2()
                                                    .border_color(ring_color),
                                            )
                                            .when(!is_selected, |r| r.bg(hover))
                                        })
                                        .when_some(
                                            render_leading(item.leading.as_ref(), &palette),
                                            |row, lead| row.child(lead),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .line_height(px(20.))
                                                .child(SharedString::from(item.label.clone())),
                                        )
                                        .when_some(item.trailing_badge.as_ref(), |row, badge| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .rounded_full()
                                                    .px(px(7.))
                                                    .py(px(1.))
                                                    .bg(rgb(palette.muted.rgb()))
                                                    .text_size(px(10.))
                                                    .text_color(rgb(palette.muted_foreground.rgb()))
                                                    .child(SharedString::from(badge.clone())),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .opacity(if is_selected { 1. } else { 0. })
                                                .text_color(rgb(palette.primary.rgb()))
                                                .child(icon(I::Check, 16.)),
                                        )
                                        .on_click(move |_, window, cx| {
                                            let _ = view.update(cx, |this, cx| {
                                                this.pick(id.clone(), window, cx)
                                            });
                                        }),
                                )
                                .into_any_element();
                            element.prepaint_as_root(
                                point(bounds.left(), bounds.top() + px(row.top)),
                                size(
                                    AvailableSpace::Definite(bounds.size.width),
                                    AvailableSpace::Definite(px(row.bottom() - row.top)),
                                ),
                                window,
                                cx,
                            );
                            mounted.push(element);
                        }
                        mounted
                    },
                    |_, mounted, window, cx| {
                        for mut element in mounted {
                            element.paint(window, cx);
                        }
                    },
                )
                .w_full()
                .h(height)
                .flex_shrink_0(),
            );
        }

        let mut scroll_container = div().relative().max_h(px(max_list_h));
        if self.fixed_list_height.is_some() {
            scroll_container = scroll_container.h(px(max_list_h));
        }

        div()
            .id("list-popover-surface")
            .when(!show_search, |surface| {
                surface.track_focus(&self.list_focus)
            })
            .flex()
            .flex_col()
            .w(px(self.width))
            .p(px(6.))
            .rounded(px(22.))
            .bg(rgb(palette.popover.rgb()))
            .border_1()
            .border_color(border)
            .shadow_lg()
            .overflow_hidden()
            .capture_key_down(cx.listener(move |list, key: &KeyDownEvent, window, cx| {
                let count = list.visible.rows.len();
                if count == 0 || (show_search && list.search.read(cx).is_composing()) {
                    return;
                }
                let from = if list.key_nav_active {
                    Some(list.highlighted)
                } else {
                    list.selected_row()
                };
                let highlighted = match key.keystroke.key.as_str() {
                    "up" => from
                        .and_then(|index| index.checked_sub(1))
                        .unwrap_or(count - 1),
                    "down" => from.map_or(0, |index| (index + 1) % count),
                    "enter" if !show_search && list.key_nav_active => {
                        if let Some(id) = list.highlighted_item().map(|item| item.id.clone()) {
                            list.pick(id, window, cx);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                        return;
                    }
                    _ => return,
                };
                list.highlighted = highlighted;
                list.scroll_to_highlight();
                list.key_nav_active = true;
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
            .when(show_search, |root| {
                root.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(43.))
                        .mb(px(4.))
                        .px(px(12.))
                        .pt(px(2.))
                        .pb(px(8.))
                        .border_b_1()
                        .border_color(rgba_alpha(palette.border, 0.60))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(palette.muted_foreground.rgb()))
                                .child(icon(I::MagnifyingGlass, 16.)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(14.))
                                .child(Input::new(&self.search)),
                        ),
                )
            })
            .child(scroll_container.child(rows).when(has_overflow, |list| {
                list.child(Scrollbar::vertical(&scroll))
            }))
            .when_some(self.footer_label.clone(), |root, footer| {
                let footer_icon = self.footer_icon;
                root.child(
                    div()
                        .mt(px(4.))
                        .pt(px(4.))
                        .border_t_1()
                        .border_color(rgba_alpha(palette.border, 0.60))
                        .child(
                            div()
                                .id("list-popover-footer")
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .h(px(ROW_HEIGHT))
                                .px(px(14.))
                                .rounded_full()
                                .cursor_pointer()
                                .text_size(px(14.))
                                .text_color(rgb(palette.muted_foreground.rgb()))
                                .hover(move |s| s.bg(hover).text_color(fg))
                                .when_some(footer_icon, |row, glyph| {
                                    row.child(div().flex_shrink_0().child(icon(glyph, 16.)))
                                })
                                .child(SharedString::from(footer))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.trigger_footer(window, cx);
                                })),
                        ),
                )
            })
            .into_any_element()
    }
}

fn rows_height<'a>(items: impl IntoIterator<Item = &'a PopoverItem>) -> f32 {
    let mut height = 0.;
    let mut previous_group = None;
    for item in items {
        if let Some(group) = item.group.as_deref()
            && previous_group != Some(group)
        {
            height += if height == 0. { 24. } else { 28. };
            previous_group = Some(group);
        }
        height += ROW_HEIGHT;
    }
    if height == 0. { 52. } else { height }
}

#[derive(Clone, Default)]
struct VisibleItems {
    rows: Rc<[VisibleItem]>,
    height: f32,
}

struct VisibleItem {
    index: usize,
    top: f32,
    header: f32,
}

impl VisibleItem {
    fn bottom(&self) -> f32 {
        self.top + self.header + ROW_HEIGHT
    }
}

impl VisibleItems {
    fn new(items: &[PopoverItem], query: &str) -> Self {
        let mut previous_group = None;
        let mut height = 0.;
        let rows = items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                query.is_empty()
                    || item.label.to_lowercase().contains(query)
                    || item.id.to_lowercase().contains(query)
                    || item.keywords.to_lowercase().contains(query)
            })
            .map(|(index, item)| {
                let mut header = 0.;
                if let Some(group) = item.group.as_deref()
                    && previous_group != Some(group)
                {
                    header = if height == 0. { 24. } else { 28. };
                    previous_group = Some(group);
                }
                let row = VisibleItem {
                    index,
                    top: height,
                    header,
                };
                height = row.bottom();
                row
            })
            .collect();
        Self { rows, height }
    }

    fn position(&self, items: &[PopoverItem], id: &str) -> Option<usize> {
        self.rows.iter().position(|row| items[row.index].id == id)
    }
}

pub fn render_leading(
    leading: Option<&PopoverLeading>,
    palette: &ThemePalette,
) -> Option<AnyElement> {
    let fg: Hsla = rgb(palette.foreground.rgb()).into();
    match leading? {
        PopoverLeading::Flag(code) => {
            let image = flag_image(code, 40)?;
            Some(
                img(image)
                    .w(px(20.))
                    .h(px(20.))
                    .rounded_full()
                    .flex_shrink_0()
                    .into_any_element(),
            )
        }
        PopoverLeading::ColorLogo(id) => {
            let image = color_logo_image(id, 32)?;
            Some(
                img(image)
                    .w(px(16.))
                    .h(px(16.))
                    .flex_shrink_0()
                    .into_any_element(),
            )
        }
        PopoverLeading::MonoLogo(path) => Some(mono_logo_svg(path, 16.0, fg).into_any_element()),
        PopoverLeading::Icon(lead) => Some(
            div()
                .text_color(fg)
                .child(icon(lead.0, 18.))
                .into_any_element(),
        ),
        PopoverLeading::Custom(text) => Some(
            div()
                .flex()
                .items_center()
                .justify_center()
                .w(px(20.))
                .text_size(px(16.))
                .text_color(fg)
                .child(text.clone())
                .into_any_element(),
        ),
    }
}

type ListTrigger = Box<dyn FnOnce(bool, &Window, &App) -> AnyElement>;

#[derive(IntoElement)]
struct ListPopover {
    id: ElementId,
    list: Entity<ListPopoverList>,
    anchor: Anchor,
    trigger: ListTrigger,
}

fn fit_list(
    anchor: Anchor,
    preferred_height: Pixels,
    bounds: Bounds<Pixels>,
    viewport: Bounds<Pixels>,
) -> (Anchor, Pixels) {
    let margin = POPOVER_GAP * 2.;
    let above = bounds.top() - viewport.top() - margin;
    let below = viewport.bottom() - bounds.bottom() - margin;
    let (other, preferred, alternative) = match anchor {
        Anchor::BottomLeft => (Anchor::TopLeft, above, below),
        Anchor::BottomCenter => (Anchor::TopCenter, above, below),
        Anchor::BottomRight => (Anchor::TopRight, above, below),
        Anchor::TopLeft => (Anchor::BottomLeft, below, above),
        Anchor::TopCenter => (Anchor::BottomCenter, below, above),
        Anchor::TopRight => (Anchor::BottomRight, below, above),
        _ => return (anchor, viewport.size.height - margin),
    };
    if preferred < preferred_height && alternative > preferred {
        (other, alternative)
    } else {
        (anchor, preferred)
    }
}

impl RenderOnce for ListPopover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let measured = window
            .use_keyed_state(
                super::keyed_id("list-popover-trigger", &self.id),
                cx,
                |_, _| Rc::new(Cell::new(None)),
            )
            .read(cx)
            .clone();
        let (anchor, available_height) = measured.get().map_or((self.anchor, None), |bounds| {
            let (anchor, height) = fit_list(
                self.anchor,
                self.list.read(cx).preferred_height(),
                bounds,
                overlay_bounds(window),
            );
            (anchor, Some(height))
        });
        let full_width = self.list.read(cx).match_trigger_width;
        let trigger_width = measured.get().map(|bounds| f32::from(bounds.size.width));
        let list_for_open = self.list.clone();
        let list_for_content = self.list;
        MumoPopover::new(self.id)
            .when(full_width, |popover| popover.w_full())
            .anchor(anchor)
            .offset(POPOVER_GAP)
            .trigger_with(move |open, window, cx| {
                div()
                    .relative()
                    .when(full_width, |trigger| trigger.w_full())
                    .child((self.trigger)(open, window, cx))
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                if measured.replace(Some(bounds)) != Some(bounds) && open {
                                    window.request_animation_frame();
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .into_any_element()
            })
            .on_open_change(move |open, window, cx| {
                if *open {
                    list_for_open.update(cx, |inner, cx| {
                        inner.reset_search(window, cx);
                    });
                    let focus_list = list_for_open.clone();
                    window.defer(cx, move |window, cx| {
                        if let Some(handle) = focus_list.read(cx).focus_handle(cx) {
                            handle.focus(window, cx);
                        }
                    });
                }
            })
            .content(move |state, _, cx| {
                let popover = cx.weak_entity();
                list_for_content.update(cx, |inner, cx| {
                    if state.is_open() {
                        inner.bind_popover(popover);
                    }
                    if full_width && let Some(width) = trigger_width && inner.width != width {
                        inner.set_width(width);
                        cx.notify();
                    }
                    if inner.available_height != available_height {
                        inner.available_height = available_height;
                        cx.notify();
                    }
                });
                list_for_content
            })
    }
}

/// Wire an anchored, searchable list around a custom trigger.
pub fn list_popover(
    id: impl Into<ElementId>,
    list: &Entity<ListPopoverList>,
    anchor: Anchor,
    trigger: impl FnOnce(bool, &Window, &App) -> AnyElement + 'static,
) -> impl IntoElement {
    ListPopover {
        id: id.into(),
        list: list.clone(),
        anchor,
        trigger: Box::new(trigger),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_uses_the_preferred_side_when_it_fits() {
        let viewport = Bounds::new(point(px(0.), px(36.)), size(px(640.), px(604.)));
        let trigger = Bounds::new(point(px(20.), px(410.)), size(px(136.), px(32.)));
        assert_eq!(
            fit_list(Anchor::BottomLeft, px(349.), trigger, viewport),
            (Anchor::BottomLeft, px(358.)),
        );
    }

    #[test]
    fn list_flips_and_fits_the_larger_side_in_a_short_window() {
        let viewport = Bounds::new(point(px(0.), px(36.)), size(px(640.), px(484.)));
        let trigger = Bounds::new(point(px(20.), px(206.)), size(px(136.), px(32.)));
        assert_eq!(
            fit_list(Anchor::BottomRight, px(349.), trigger, viewport),
            (Anchor::TopRight, px(266.)),
        );
    }

    #[test]
    fn filtering_preserves_group_headers_and_virtual_row_offsets() {
        let items = vec![
            PopoverItem::new("a", "Alpha").with_group("Provider A"),
            PopoverItem::new("b", "Beta").with_group("Provider A"),
            PopoverItem::new("c", "Gamma").with_group("Provider C"),
        ];
        let full = VisibleItems::new(&items, "");
        assert_eq!(full.rows[1].top, 60.);
        assert_eq!(full.rows[2].top, 96.);
        assert_eq!(full.height, 160.);
        let filtered = VisibleItems::new(&items, "gamma");
        assert_eq!(filtered.position(&items, "c"), Some(0));
        assert_eq!(filtered.rows[0].header, 24.);
        assert_eq!(filtered.height, 60.);
    }
}
