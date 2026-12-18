// The mark picker for the writing style editor: a square trigger that opens a popover with an
// emoji tab and a Phosphor icon tab, mirroring the previous web implementation's grid, search
// and keyboard behavior. Emoji data comes from the bundled Emojibase files (Japanese labels and
// tags, with the English CLDR names added to the search); icons come from the Phosphor selection
// the app ships. Both are parsed once, the first time a picker opens.

use crate::components::SmoothScrollExt;
use crate::components::button::ButtonLabelExt as _;
use crate::components::input::InputLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

use gpui_kit::{
    Entity, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, ScrollEvent,
    ScrollHandle, StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window,
    base::{
        PopoverState,
        input::{Input, InputEvent, InputState},
    },
    point,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::style::{ICON_PREFIX, single_emoji};

use crate::assets::{PhosphorIcon, icon};

use crate::settings::*;

const EMOJI_JA: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/data/emojibase-ja.json"
));
const EMOJI_EN: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/data/emojibase-en.json"
));
const PHOSPHOR: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/data/phosphor-selection.json"
));

/// Grid and layout metrics; the scroll math below relies on these exact values.
const COLUMNS: usize = 8;
const CELL: f32 = 36.;
const CELL_GAP: f32 = 6.;
/// One row of cells (CELL + CELL_GAP); the free-emoji row uses the same pitch.
const ROW_PITCH: f32 = CELL + CELL_GAP;
const LABEL_PITCH: f32 = 26.;
/// Grid viewport height, a bit over six rows.
const VIEW: f32 = 276.;
/// Cells rendered at once; the rest is revealed as the scroll end comes near.
const CHUNK: usize = COLUMNS * 24;
/// Distance from the scroll end, in pixels, that reveals the next chunk.
const REVEAL_MARGIN: f32 = 180.;

// Emojibase's group order is fixed; "component" (skin tones, hair) is left out because its
// entries are parts, not marks.
const EMOJI_GROUPS: [Option<usize>; 10] = [
    Some(ui_key!(
        "settings.styles.emoji_category.smileys_and_emotion"
    )),
    Some(ui_key!("settings.styles.emoji_category.people_and_body")),
    None,
    Some(ui_key!("settings.styles.emoji_category.animals_and_nature")),
    Some(ui_key!("settings.styles.emoji_category.food_and_drink")),
    Some(ui_key!("settings.styles.emoji_category.travel_and_places")),
    Some(ui_key!("settings.styles.emoji_category.activities")),
    Some(ui_key!("settings.styles.emoji_category.objects")),
    Some(ui_key!("settings.styles.emoji_category.symbols")),
    Some(ui_key!("settings.styles.emoji_category.flags")),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Emoji,
    Icon,
}

struct MarkCell {
    /// The mark it stands for, which also names it for the keyboard.
    mark: String,
    label: String,
    english_label: Option<String>,
    /// Lowercase text the search matches: the mark, the Japanese label and tags, the English ones.
    search: String,
    icon: Option<PhosphorIcon>,
}

struct MarkSection {
    label: Option<usize>,
    cells: Vec<MarkCell>,
}

static EMOJI: LazyLock<Vec<MarkSection>> = LazyLock::new(build_emoji_sections);
static ICONS: LazyLock<Vec<MarkSection>> = LazyLock::new(build_icon_sections);

/// Windows draws country flags as two letters, so pairs of regional indicators are left out;
/// the other flags render.
fn is_country_flag(unicode: &str) -> bool {
    let mut chars = unicode.chars();
    let is_indicator = |c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    match (chars.next(), chars.next(), chars.next()) {
        (Some(first), Some(second), None) => is_indicator(first) && is_indicator(second),
        _ => false,
    }
}

fn tags_of(entry: &serde_json::Value) -> String {
    entry["tags"]
        .as_array()
        .map(|tags| {
            tags.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default()
}

fn build_emoji_sections() -> Vec<MarkSection> {
    let ja: Vec<Value> = serde_json::from_str(EMOJI_JA).unwrap_or_default();
    let en: Vec<Value> = serde_json::from_str(EMOJI_EN).unwrap_or_default();
    let english: BTreeMap<&str, &Value> = en
        .iter()
        .filter_map(|entry| Some((entry["hexcode"].as_str()?, entry)))
        .collect();
    let mut sections = Vec::new();
    for (group, &label) in EMOJI_GROUPS.iter().enumerate() {
        let Some(label) = label else {
            continue;
        };
        let mut cells: Vec<(u64, MarkCell)> = ja
            .iter()
            .filter_map(|entry| {
                if entry["group"].as_u64()? != group as u64 {
                    return None;
                }
                let unicode = entry["unicode"].as_str()?;
                if is_country_flag(unicode) {
                    return None;
                }
                let label = entry["label"].as_str()?;
                let hexcode = entry["hexcode"].as_str().unwrap_or_default();
                let english = english.get(hexcode);
                let search = format!(
                    "{unicode} {label} {} {}",
                    tags_of(entry),
                    english
                        .map(|entry| format!(
                            "{} {}",
                            entry["label"].as_str().unwrap_or_default(),
                            tags_of(entry)
                        ))
                        .unwrap_or_default()
                )
                .to_lowercase();
                let order = entry["order"].as_u64().unwrap_or_default();
                Some((
                    order,
                    MarkCell {
                        mark: unicode.to_owned(),
                        label: label.to_owned(),
                        english_label: english.and_then(|e| e["label"].as_str()).map(str::to_owned),
                        search,
                        icon: None,
                    },
                ))
            })
            .collect();
        cells.sort_by_key(|(order, _)| *order);
        sections.push(MarkSection {
            label: Some(label),
            cells: cells.into_iter().map(|(_, cell)| cell).collect(),
        });
    }
    sections
}

/// An icon name as words: "ArrowUUpLeft" → "Arrow u up left", so the search reads naturally.
fn icon_label(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut words = String::new();
    for (index, &c) in chars.iter().enumerate() {
        let previous = index.checked_sub(1).map_or('\0', |at| chars[at]);
        let next = chars.get(index + 1).copied().unwrap_or('\0');
        let boundary = c.is_ascii_uppercase()
            && (previous.is_ascii_lowercase()
                || previous.is_ascii_digit()
                || (previous.is_ascii_uppercase() && next.is_ascii_lowercase()));
        if boundary && !words.is_empty() {
            words.push(' ');
        }
        words.push(c);
    }
    let mut label = words.to_lowercase();
    label[..1].make_ascii_uppercase();
    label
}

fn pascal_name(name: &str) -> String {
    name.split('-')
        .filter_map(|part| {
            let mut chars = part.chars();
            Some(chars.next()?.to_ascii_uppercase().to_string() + chars.as_str())
        })
        .collect()
}

fn build_icon_sections() -> Vec<MarkSection> {
    let value: Value = serde_json::from_str(PHOSPHOR).unwrap_or_default();
    let mut names: BTreeSet<String> = BTreeSet::new();
    if let Some(entries) = value["icons"].as_array() {
        for entry in entries {
            for name in entry["properties"]["name"]
                .as_str()
                .unwrap_or_default()
                .split(", ")
            {
                let name = pascal_name(name);
                if !name.is_empty() {
                    names.insert(name);
                }
            }
        }
    }
    let cells = names
        .into_iter()
        .filter_map(|name| {
            let symbol = PhosphorIcon::from_pascal_name(&name)?;
            let label = icon_label(&name);
            let search = format!("{label} {name}").to_lowercase();
            Some(MarkCell {
                mark: format!("{ICON_PREFIX}{name}"),
                label,
                english_label: None,
                search,
                icon: Some(symbol),
            })
        })
        .collect();
    vec![MarkSection { label: None, cells }]
}

/// Every word of the query must appear in the cell's search text.
fn matches_query(cell: &MarkCell, query: &str) -> bool {
    query
        .split_whitespace()
        .all(|word| cell.search.contains(word))
}

type Found = Vec<(&'static MarkSection, Vec<&'static MarkCell>)>;

fn section_total(found: &Found) -> usize {
    found.iter().map(|(_, cells)| cells.len()).sum()
}

fn cut(found: &Found, limit: usize) -> (Found, bool) {
    let mut cut = Vec::new();
    let mut left = limit;
    for (section, cells) in found {
        if left == 0 {
            break;
        }
        let take = cells.len().min(left);
        cut.push((*section, cells[..take].to_vec()));
        left -= take;
    }
    (cut, section_total(found) > limit)
}

/// What the grid draws: the free-emoji row, section labels, and rows of cell indexes.
enum Block {
    Free { index: usize, y: f32 },
    Label { text: &'static str },
    Cells { indices: Vec<usize>, y: f32 },
}

struct Key {
    mark: String,
    label: String,
    icon: Option<PhosphorIcon>,
}

struct Grid {
    keys: Vec<Key>,
    blocks: Vec<Block>,
    height: f32,
    more: bool,
}

struct CachedSearch {
    tab: Tab,
    query: String,
    found: Found,
    total: usize,
}

fn grid_from(tab: Tab, limit: usize, found: &Found, query: &str) -> Grid {
    let (cut, more) = cut(found, limit);
    let mut keys: Vec<Key> = Vec::new();
    let mut blocks: Vec<Block> = Vec::new();
    let mut y = 0.;
    // A typed or pasted emoji that is not in the grid gets its own row; the icon tab has none.
    let free = if tab == Tab::Emoji {
        single_emoji(query).filter(|free| {
            !found
                .iter()
                .any(|(_, cells)| cells.iter().any(|cell| &cell.mark == free))
        })
    } else {
        None
    };
    if let Some(free) = free {
        keys.push(Key {
            mark: free.to_owned(),
            label: ui_text!("settings.styles.icon_picker.use_emoji").to_owned(),
            icon: None,
        });
        blocks.push(Block::Free {
            index: keys.len() - 1,
            y,
        });
        y += ROW_PITCH;
    }
    for (section, cells) in &cut {
        if let Some(label) = section.label {
            blocks.push(Block::Label {
                text: crate::i18n::lookup(label),
            });
            y += LABEL_PITCH;
        }
        for chunk in cells.chunks(COLUMNS) {
            let indices: Vec<usize> = chunk
                .iter()
                .map(|cell| {
                    keys.push(Key {
                        mark: cell.mark.clone(),
                        label: if crate::i18n::current_locale_id() == "ja" {
                            cell.label.clone()
                        } else {
                            cell.english_label.as_ref().unwrap_or(&cell.label).clone()
                        },
                        icon: cell.icon,
                    });
                    keys.len() - 1
                })
                .collect();
            blocks.push(Block::Cells { indices, y });
            y += ROW_PITCH;
        }
    }
    Grid {
        keys,
        blocks,
        height: y,
        more,
    }
}

pub(in crate::settings) struct MarkPicker {
    settings: WeakEntity<SettingsView>,
    value: String,
    search: Entity<InputState>,
    tab: Tab,
    /// The flat index in `Grid::keys` the keyboard is on, told apart from the pointer.
    selected: Option<usize>,
    limit: usize,
    cache: Option<CachedSearch>,
    palette: Option<ThemePalette>,
    scroll: ScrollHandle,
    popover: Option<WeakEntity<PopoverState>>,
    _events: Subscription,
}

impl MarkPicker {
    pub(in crate::settings) fn new(
        settings: WeakEntity<SettingsView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .input_label(ui_text!("common.search"))
                .placeholder(ui_text!("common.search"))
        });
        let events = cx.subscribe_in(&search, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                // Typing puts the keyboard on the first match, as in the previous picker.
                let empty = this.search.read(cx).value().trim().is_empty();
                this.selected = (!empty).then_some(0);
                this.limit = CHUNK;
                this.scroll.set_offset(point(px(0.), px(0.)));
                cx.notify();
            }
        });
        Self {
            settings,
            value: String::new(),
            search,
            tab: Tab::Emoji,
            selected: None,
            limit: CHUNK,
            cache: None,
            palette: None,
            scroll: ScrollHandle::new(),
            popover: None,
            _events: events,
        }
    }

    pub(in crate::settings) fn search_focus(&self, cx: &App) -> gpui_kit::FocusHandle {
        self.search.read(cx).focus_handle(cx)
    }

    /// The palette to draw with and the popover to dismiss, set on the way into the content.
    pub(in crate::settings) fn attach(
        &mut self,
        palette: ThemePalette,
        popover: WeakEntity<PopoverState>,
    ) {
        self.palette = Some(palette);
        self.popover = Some(popover);
    }

    /// Starts a fresh picker session, following the current mark's tab.
    pub(in crate::settings) fn reset(
        &mut self,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.value = value;
        self.tab = if self.value.starts_with(ICON_PREFIX) {
            Tab::Icon
        } else {
            Tab::Emoji
        };
        self.selected = None;
        self.limit = CHUNK;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn switch_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        self.selected = None;
        self.limit = CHUNK;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn ensure_cache(&mut self, cx: &App) -> &CachedSearch {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let tab = self.tab;
        let needs_rebuild = match &self.cache {
            Some(cached) => cached.tab != tab || cached.query != query,
            None => true,
        };
        if needs_rebuild {
            let source: &'static [MarkSection] = match tab {
                Tab::Emoji => &EMOJI,
                Tab::Icon => &ICONS,
            };
            let found: Found = source
                .iter()
                .filter_map(|section| {
                    let cells: Vec<&'static MarkCell> = section
                        .cells
                        .iter()
                        .filter(|cell| matches_query(cell, &query))
                        .collect();
                    (!cells.is_empty()).then_some((section, cells))
                })
                .collect();
            let total = section_total(&found);
            self.cache = Some(CachedSearch {
                tab,
                query,
                found,
                total,
            });
        }
        self.cache.as_ref().expect("search cache populated")
    }

    /// Reveals the next chunk when the scroll end is near, so a long drag or a scrollbar pull
    /// never stalls. Returns true when `limit` grew.
    fn reveal(&mut self, total: usize) -> bool {
        if total <= self.limit {
            return false;
        }
        let max = self.scroll.max_offset().y;
        if max <= px(0.) || -self.scroll.offset().y < max - px(REVEAL_MARGIN) {
            return false;
        }
        self.limit += CHUNK;
        true
    }

    fn grid(&mut self, cx: &App) -> Grid {
        let query = self.search.read(cx).value().trim().to_owned();
        self.ensure_cache(cx);
        let cached = self.cache.as_ref().expect("search cache populated");
        grid_from(self.tab, self.limit, &cached.found, &query)
    }

    /// Where a key takes the keyboard's cell in the rows as drawn; up and down keep the column
    /// where the row allows. Returns false when the key belongs to the search text instead.
    fn move_selection(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let grid = self.grid(cx);
        if grid.keys.is_empty() {
            return false;
        }
        let rows: Vec<Vec<usize>> = grid
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Free { index, .. } => Some(vec![*index]),
                Block::Cells { indices, .. } => Some(indices.clone()),
                Block::Label { .. } => None,
            })
            .collect();
        let next = match self.selected {
            None => match key {
                "up" | "down" => Some(
                    grid.keys
                        .iter()
                        .position(|cell| cell.mark == self.value)
                        .unwrap_or(0),
                ),
                // Left, right, home and end move the caret in the search text until the
                // keyboard is in the grid.
                _ => return false,
            },
            Some(from) => {
                let last = grid.keys.len() - 1;
                Some(match key {
                    "left" => from.saturating_sub(1),
                    "right" => (from + 1).min(last),
                    "home" => 0,
                    "end" => last,
                    "up" | "down" => match rows.iter().position(|row| row.contains(&from)) {
                        None => from,
                        Some(row) => {
                            let column = rows[row].iter().position(|&at| at == from).unwrap_or(0);
                            let target = if key == "up" {
                                row.checked_sub(1)
                            } else {
                                (row + 1 < rows.len()).then_some(row + 1)
                            };
                            target
                                .and_then(|next| rows.get(next))
                                .map_or(from, |next| next[column.min(next.len() - 1)])
                        }
                    },
                    _ => from,
                })
            }
        };
        let Some(next) = next else { return true };
        self.selected = Some(next);
        if grid.more && next + COLUMNS * 2 >= grid.keys.len() {
            self.limit += CHUNK;
        }
        self.ensure_visible(next, &grid);
        true
    }

    /// Keeps the keyboard's cell in view; the layout heights are the constants above.
    fn ensure_visible(&mut self, index: usize, grid: &Grid) {
        let Some(y) = grid.blocks.iter().find_map(|block| match block {
            Block::Free { index: at, y } if *at == index => Some(*y),
            Block::Cells { indices, y } if indices.contains(&index) => Some(*y),
            _ => None,
        }) else {
            return;
        };
        let max = f32::from(self.scroll.max_offset().y);
        let viewport = if max > 0. {
            VIEW.min((grid.height - max).max(0.))
        } else {
            VIEW
        };
        let mut offset = f32::from(-self.scroll.offset().y);
        if y < offset {
            offset = y;
        } else if y + CELL > offset + viewport {
            offset = y + CELL - viewport;
        }
        self.scroll.set_offset(point(px(0.), px(-offset)));
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(popover) = self.popover.as_ref().and_then(|weak| weak.upgrade()) {
            popover.update(cx, |popover, cx| popover.dismiss(window, cx));
        }
    }

    fn pick(&mut self, mark: String, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss(window, cx);
        if let Some(settings) = self.settings.upgrade() {
            settings.update(cx, |this, cx| this.set_style_mark(mark, cx));
        }
    }

    fn pick_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let grid = self.grid(cx);
        let Some(selected) = self.selected else {
            return;
        };
        if let Some(key) = grid.keys.get(selected) {
            let mark = key.mark.clone();
            self.pick(mark, window, cx);
        }
    }
}

impl Render for MarkPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(p) = self.palette else {
            return div().into_any_element();
        };
        let query = self.search.read(cx).value().trim().to_owned();
        let total = self.ensure_cache(cx).total;
        // A scrollbar drag re-renders without a wheel event, so the reveal check also runs here.
        self.reveal(total);
        let grid = {
            let cached = self.cache.as_ref().expect("search cache populated");
            grid_from(self.tab, self.limit, &cached.found, &query)
        };
        let selected = self.selected;
        let scroll = self.scroll.clone();
        let tabs = div().flex().gap(px(4.)).children(
            [
                (
                    Tab::Emoji,
                    "mark-tab-emoji",
                    ui_text!("settings.styles.icon_picker.emoji_tab"),
                ),
                (
                    Tab::Icon,
                    "mark-tab-icon",
                    ui_text!("settings.styles.icon_picker.icon_tab"),
                ),
            ]
            .into_iter()
            .map(|(tab, id, label)| {
                Button::new(id)
                    .h(px(30.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .text_role(TextRole::Secondary)
                    .hover(|style| style.bg(rgb(p.muted.rgb())))
                    .when(self.tab == tab, |button| {
                        button
                            .bg(rgb(p.accent.rgb()))
                            .text_color(rgb(p.accent_foreground.rgb()))
                    })
                    .text_label(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.switch_tab(tab, cx)))
            }),
        );
        let mut area = div()
            .id("mark-grid")
            .max_h(px(VIEW))
            .overflow_y_scroll()
            .smooth_scroll(&scroll)
            .on_scroll(cx.listener(|this, _: &ScrollEvent, _, cx| {
                let total = this.ensure_cache(cx).total;
                if this.reveal(total) {
                    cx.notify();
                }
            }));
        if grid.keys.is_empty() {
            area = area.child(
                div()
                    .p(px(10.))
                    .text_role(TextRole::Helper)
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(ui_text!("common.no_results")),
            );
        }
        for block in &grid.blocks {
            area = match block {
                Block::Label { text, .. } => area.child(
                    div()
                        .h(px(LABEL_PITCH))
                        .flex()
                        .items_center()
                        .text_role(TextRole::Caption)
                        .text_color(rgb(p.muted_foreground.rgb()))
                        .child(*text),
                ),
                Block::Free { index, .. } => {
                    let mark = grid.keys[*index].mark.clone();
                    let chosen = grid.keys[*index].mark == self.value;
                    let keyed = selected == Some(*index);
                    area.child(
                        Button::new("mark-free")
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .w_full()
                            .h(px(CELL))
                            .mb(px(CELL_GAP))
                            .px(px(10.))
                            .rounded(px(10.))
                            .hover(|style| style.bg(rgb(p.muted.rgb())))
                            .when(chosen, |button| {
                                button
                                    .bg(rgb(p.accent.rgb()))
                                    .text_color(rgb(p.accent_foreground.rgb()))
                            })
                            .when(keyed && !chosen, |button| button.bg(rgb(p.secondary.rgb())))
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .line_height(px(20.))
                                    .child(mark.clone()),
                            )
                            .text_label(ui_text!("settings.styles.icon_picker.use_emoji"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.pick(mark.clone(), window, cx)
                            })),
                    )
                }
                Block::Cells { indices, .. } => area.child(
                    div()
                        .flex()
                        .gap(px(CELL_GAP))
                        .h(px(CELL))
                        .mb(px(CELL_GAP))
                        .children(indices.iter().map(|&index| {
                            let key = &grid.keys[index];
                            let mark = key.mark.clone();
                            let pick_mark = mark.clone();
                            let label = key.label.clone();
                            let chosen = mark == self.value;
                            let keyed = selected == Some(index);
                            Button::new(("mark-cell", index))
                                .w(px(CELL))
                                .h(px(CELL))
                                .flex_shrink_0()
                                .rounded(px(CELL / 2.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|style| style.bg(rgb(p.muted.rgb())))
                                .when(chosen, |button| {
                                    button
                                        .bg(rgb(p.accent.rgb()))
                                        .text_color(rgb(p.accent_foreground.rgb()))
                                })
                                .when(keyed && !chosen, |button| button.bg(rgb(p.secondary.rgb())))
                                .accessibility_label(label.clone())
                                .child(match key.icon {
                                    Some(symbol) => icon(symbol, 20.).into_any_element(),
                                    None => div()
                                        .text_size(px(20.))
                                        .line_height(px(20.))
                                        .child(mark)
                                        .into_any_element(),
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.pick(pick_mark.clone(), window, cx);
                                }))
                        })),
                ),
            };
        }
        div()
            .id("mark-picker")
            .flex()
            .flex_col()
            .w(px(346.))
            .p(px(8.))
            .gap(px(8.))
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(p.border.rgb()))
            .bg(rgb(p.popover.rgb()))
            .shadow_md()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let composing = this.search.read(cx).is_composing();
                match event.keystroke.key.as_str() {
                    // No key leaves the popover: the style editor would otherwise see Esc
                    // and Enter as its own save and cancel.
                    "escape" if !composing => this.dismiss(window, cx),
                    "enter" if !composing => this.pick_selected(window, cx),
                    "up" | "down" | "left" | "right" | "home" | "end" if !composing => {
                        if !this.move_selection(event.keystroke.key.as_str(), cx) {
                            return;
                        }
                    }
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
            .child(tabs)
            .child(
                div()
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(p.input.rgb()))
                    .bg(rgb(p.content.rgb()))
                    .px(px(10.))
                    .py(px(6.))
                    .child(Input::new(&self.search)),
            )
            .child(
                div()
                    .relative()
                    .child(area)
                    .child(Scrollbar::vertical(&scroll)),
            )
            .into_any_element()
    }
}
