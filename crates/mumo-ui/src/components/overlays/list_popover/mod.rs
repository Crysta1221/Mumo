mod view;

use crate::components::SmoothScrollExt;
use crate::components::input::InputLabelExt as _;
use std::{cell::Cell, rc::Rc};

use super::popover::popover_bounds;
use crate::components::MumoPopover;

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
use mumo_core::theme::ThemePalette;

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
    search_keys: Vec<String>,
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
                .input_label(title.clone())
                .placeholder(ui_fmt!(
                    "components.select.search_placeholder",
                    title = title
                ))
        });
        let list_focus = cx.focus_handle();
        let sub = cx.subscribe_in(
            &search,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = state.read(cx).value();
                    this.visible =
                        VisibleItems::new_with_keys(&this.items, &this.search_keys, &query);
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
            search_keys: Vec::new(),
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
            input.set_accessibility(
                gpui_kit::base::input::InputAccessibility::new(Some(gpui_kit::Role::TextInput))
                    .with_label(Some(title.to_owned().into())),
            );
            input.set_placeholder(
                ui_fmt!("components.select.search_placeholder", title = title),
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
            self.search_keys = build_search_keys(&self.items);
            let query = self.search.read(cx).value();
            self.visible = VisibleItems::new_with_keys(&self.items, &self.search_keys, &query);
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
        self.visible = VisibleItems::new_with_keys(&self.items, &self.search_keys, "");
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

fn build_search_keys(items: &[PopoverItem]) -> Vec<String> {
    items
        .iter()
        .map(|item| {
            let mut key =
                String::with_capacity(item.label.len() + item.id.len() + item.keywords.len() + 2);
            key.push_str(&item.label);
            key.push('\0');
            key.push_str(&item.id);
            key.push('\0');
            key.push_str(&item.keywords);
            if key.is_ascii() {
                key.make_ascii_lowercase();
                key
            } else {
                key.to_lowercase()
            }
        })
        .collect()
}

impl VisibleItems {
    #[cfg_attr(not(test), allow(dead_code))]
    fn new(items: &[PopoverItem], query: &str) -> Self {
        if query.trim().is_empty() {
            return Self::new_with_keys(items, &[], "");
        }
        let search_keys = build_search_keys(items);
        Self::new_with_keys(items, &search_keys, query)
    }

    fn new_with_keys(items: &[PopoverItem], search_keys: &[String], query: &str) -> Self {
        let query = query.trim().to_lowercase();
        let mut previous_group = None;
        let mut height = 0.;
        let rows = items
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                query.is_empty()
                    || search_keys
                        .get(*index)
                        .is_some_and(|key| key.contains(query.as_str()))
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

type ListTrigger = Box<dyn FnOnce(bool, FocusHandle) -> AnyElement>;

#[derive(IntoElement)]
struct ListPopover {
    id: ElementId,
    list: Entity<ListPopoverList>,
    anchor: Anchor,
    trigger: ListTrigger,
}

pub(super) fn fit_list(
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
                crate::components::keyed_id("list-popover-trigger", &self.id),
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
                popover_bounds(window),
            );
            (anchor, Some(height))
        });
        let focus = window
            .use_keyed_state(
                crate::components::keyed_id("list-popover-focus", &self.id),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone();
        let full_width = self.list.read(cx).match_trigger_width;
        let trigger_width = measured.get().map(|bounds| f32::from(bounds.size.width));
        let list_for_open = self.list.clone();
        let list_for_content = self.list;
        MumoPopover::new(self.id)
            .when(full_width, |popover| popover.w_full())
            .anchor(anchor)
            .offset(POPOVER_GAP)
            .trigger_with(move |open, _, _| {
                div()
                    .relative()
                    .when(full_width, |trigger| trigger.w_full())
                    .child((self.trigger)(open, focus))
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
                    if full_width
                        && let Some(width) = trigger_width
                        && inner.width != width
                    {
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
    trigger: impl FnOnce(bool, FocusHandle) -> AnyElement + 'static,
) -> impl IntoElement {
    ListPopover {
        id: id.into(),
        list: list.clone(),
        anchor,
        trigger: Box::new(trigger),
    }
}

#[cfg(test)]
mod tests;
