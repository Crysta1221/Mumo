use crate::typography::{TextRole, TextRoleExt};

mod selectable;

use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon, icon_weighted},
    components::{
        ButtonSize,
        highlight::{paint_bottom_bands, paint_code_chips},
        mumo_icon_button, result_card, with_tooltip,
    },
    motion::rgba_alpha,
};
use gpui_kit::{
    AnyElement, ClipboardItem, Div, FontStyle, FontWeight, HighlightStyle, InteractiveElement as _,
    InteractiveText, IntoElement, ParentElement, SharedString, StatefulInteractiveElement as _,
    StrikethroughStyle, Styled, StyledText,
    base::{SelectableText, TextSelection},
    canvas, div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    markdown::{AlertKind, Container, Example, MarkdownNode, parse_markdown},
    theme::{ColorScheme, ThemePalette},
};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;

use super::translation::{small_flag, status_tint};
use super::{MessageControls, speak_button};
use selectable::SelectableStyled;

struct Examples<'a> {
    message: Option<MessageControls<'a>>,
    scope: String,
    next: std::cell::Cell<usize>,
    next_inline: std::cell::Cell<usize>,
    selection_order: u64,
}

impl Examples<'_> {
    fn next_card(&self) -> usize {
        let index = self.next.get();
        self.next.set(index + 1);
        index
    }

    fn next_inline(&self) -> usize {
        let index = self.next_inline.get();
        self.next_inline.set(index + 1);
        index
    }

    fn order(&self, index: usize) -> u64 {
        self.selection_order + index as u64
    }

    fn element_id(&self, kind: &str, index: usize) -> SharedString {
        SharedString::from(format!("{}-{kind}-{index}", self.scope))
    }
}

pub(crate) fn markdown_view(
    text: &str,
    message: Option<MessageControls<'_>>,
    palette: &ThemePalette,
    scheme: ColorScheme,
) -> Div {
    let order = message.map_or(0, |controls| controls.selection_order);
    markdown_at(text, message, palette, scheme, order)
}

pub(super) fn markdown_at(
    text: &str,
    message: Option<MessageControls<'_>>,
    palette: &ThemePalette,
    scheme: ColorScheme,
    selection_order: u64,
) -> Div {
    let scope = match message {
        Some(state) => state.id.to_owned(),
        None => {
            let mut hasher = DefaultHasher::new();
            text.hash(&mut hasher);
            format!("md-{:x}", hasher.finish())
        }
    };
    let cards = Examples {
        message,
        scope,
        next: std::cell::Cell::new(0),
        next_inline: std::cell::Cell::new(0),
        selection_order,
    };
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .min_w_0()
        .text_role(TextRole::Body)
        .text_color(rgb(palette.foreground.rgb()))
        .children(
            parse_markdown(text, message.is_none())
                .iter()
                .map(|node| block(node, palette, scheme, &cards)),
        )
}

fn table_row(
    children: &[MarkdownNode],
    palette: &ThemePalette,
    scheme: ColorScheme,
    cards: &Examples,
) -> Div {
    div()
        .flex()
        .children(children.iter().enumerate().map(|(i, node)| {
            div()
                .flex_1()
                .min_w_0()
                .px(px(14.))
                .py(px(10.))
                .when(i + 1 < children.len(), |cell| {
                    cell.border_r_1()
                        .border_color(rgba_alpha(palette.foreground, 0.10))
                })
                .child(block(node, palette, scheme, cards))
        }))
}

fn block(
    node: &MarkdownNode,
    palette: &ThemePalette,
    scheme: ColorScheme,
    cards: &Examples,
) -> AnyElement {
    match node {
        MarkdownNode::Examples(examples) => {
            examples_view(examples, palette, cards).into_any_element()
        }
        MarkdownNode::Rule => div()
            .w_full()
            .h(px(1.))
            .bg(rgb(palette.border.rgb()))
            .into_any_element(),
        MarkdownNode::Container { kind, children } => match kind {
            Container::Heading(level) => div()
                .text_role(match level {
                    0 | 1 => TextRole::PageHeading,
                    2 => TextRole::Subheading,
                    _ => TextRole::SectionHeading,
                })
                .font_weight(FontWeight::SEMIBOLD)
                .child(inline(children, palette, scheme, cards))
                .into_any_element(),
            Container::Paragraph => inline(children, palette, scheme, cards),
            Container::Quote(alert) => {
                quote(*alert, children, palette, scheme, cards).into_any_element()
            }
            Container::List(start) => div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .pl(px(12.))
                .children(children.iter().enumerate().map(|(i, node)| {
                    let marker =
                        start.map_or_else(|| "•".into(), |start| format!("{}.", start + i as u64));
                    div()
                        .flex()
                        .items_start()
                        .gap(px(7.))
                        .child(
                            div()
                                .text_color(rgb(palette.muted_foreground.rgb()))
                                .child(marker),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(block(node, palette, scheme, cards)),
                        )
                }))
                .into_any_element(),
            Container::Table(columns) => {
                let radius = px(18.);
                let inner_radius = radius - px(1.);
                div()
                    .id(cards.element_id("table", cards.next_inline()))
                    .min_w_0()
                    .w_full()
                    .overflow_x_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w_full()
                            .min_w(px(columns.len() as f32 * 120.))
                            .rounded(radius)
                            .border_1()
                            .border_color(rgba_alpha(palette.foreground, 0.18))
                            .overflow_hidden()
                            .children(children.iter().map(|node| {
                                let MarkdownNode::Container {
                                    kind: Container::TableHead,
                                    children: cells,
                                } = node
                                else {
                                    return block(node, palette, scheme, cards);
                                };
                                table_row(cells, palette, scheme, cards)
                                    .rounded_t(inner_radius)
                                    .when(children.len() == 1, |row| row.rounded_b(inner_radius))
                                    .bg(rgb(palette.secondary.rgb()))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .into_any_element()
                            })),
                    )
                    .into_any_element()
            }
            Container::TableRow => table_row(children, palette, scheme, cards)
                .border_t_1()
                .border_color(rgba_alpha(palette.foreground, 0.18))
                .into_any_element(),
            Container::ListItem | Container::Other => div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .children(
                    children
                        .chunk_by(|left, right| is_inline(left) && is_inline(right))
                        .map(|group| {
                            if is_inline(&group[0]) {
                                inline(group, palette, scheme, cards)
                            } else {
                                block(&group[0], palette, scheme, cards)
                            }
                        }),
                )
                .into_any_element(),
            _ => inline(std::slice::from_ref(node), palette, scheme, cards),
        },
        _ => inline(std::slice::from_ref(node), palette, scheme, cards),
    }
}

fn is_inline(node: &MarkdownNode) -> bool {
    match node {
        MarkdownNode::Container { kind, .. } => matches!(
            kind,
            Container::Strong
                | Container::Emphasis
                | Container::Strikethrough
                | Container::Underline
                | Container::Link(_)
        ),
        MarkdownNode::Rule | MarkdownNode::Examples(_) => false,
        _ => true,
    }
}

fn quote(
    alert: Option<AlertKind>,
    nodes: &[MarkdownNode],
    palette: &ThemePalette,
    scheme: ColorScheme,
    cards: &Examples,
) -> Div {
    let Some(kind) = alert else {
        return div()
            .flex()
            .items_start()
            .gap(px(12.))
            .px(px(16.))
            .py(px(12.))
            .rounded(px(18.))
            .bg(rgba_alpha(palette.primary, 0.10))
            .child(
                div()
                    .mt(px(6.))
                    .flex_shrink_0()
                    .text_color(rgb(palette.primary.rgb()))
                    .child(icon_weighted(I::Quotes, 16., PhosphorWeight::Fill)),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .children(nodes.iter().map(|node| block(node, palette, scheme, cards))),
            );
    };
    let (label, glyph, status) = match kind {
        AlertKind::Note => (
            ui_text!("messages.markdown.callout.note"),
            I::Info,
            palette.status.info,
        ),
        AlertKind::Tip => (
            ui_text!("messages.markdown.callout.tip"),
            I::Lightbulb,
            palette.status.good,
        ),
        AlertKind::Important => (
            ui_text!("messages.markdown.callout.important"),
            I::WarningCircle,
            palette.status.important,
        ),
        AlertKind::Warning => (
            ui_text!("messages.markdown.callout.caution"),
            I::Warning,
            palette.status.warn,
        ),
        AlertKind::Caution => (
            ui_text!("messages.markdown.callout.warning"),
            I::WarningOctagon,
            palette.status.bad,
        ),
    };
    let (color, bg) = status_tint(status);
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .px(px(16.))
        .py(px(12.))
        .rounded(px(18.))
        .bg(bg)
        .text_color(rgb(palette.foreground.rgb()))
        .child(
            div()
                .flex()
                .gap(px(6.))
                .items_center()
                .text_role(TextRole::UiBody)
                .text_color(color)
                .font_weight(FontWeight::SEMIBOLD)
                .child(icon(glyph, 17.))
                .child(label),
        )
        .children(nodes.iter().map(|node| block(node, palette, scheme, cards)))
}

fn example_slot(message: &str, card: usize, row: usize) -> String {
    format!("{message}-example-{card}-{row}")
}

fn examples_view(examples: &[Example], palette: &ThemePalette, cards: &Examples) -> Div {
    let id = cards.next_card();
    let speech = |row: usize, example: &Example| {
        let state = cards.message?;
        let language = example.language?;
        let slot = example_slot(state.id, id, row);
        Some(speak_button(
            SharedString::from(format!("{slot}-speak")),
            slot,
            example.text.clone(),
            language.code.to_owned(),
            palette,
            state,
        ))
    };
    let Some((main, rest)) = examples.split_first() else {
        return div();
    };
    let lang_label = main
        .language
        .map(|lang| lang.name)
        .or(main.tag.as_deref())
        .unwrap_or("");
    let copy = main.text.clone();

    let tab = (!lang_label.is_empty()).then(|| {
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_color(rgb(palette.secondary_foreground.rgb()))
            .child(small_flag(lang_label))
            .child(lang_label.to_owned())
    });

    let body = div()
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(18.))
                .pt(px(14.))
                .pb(px(4.))
                .text_role(TextRole::QuizPrompt)
                .child(
                    SelectableText::new(cards.element_id("example-main", id), main.text.clone())
                        .document_order(cards.order(cards.next_inline())),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(12.))
                .pb(px(10.))
                .text_color(rgb(palette.muted_foreground.rgb()))
                .children(speech(0, main))
                .child(with_tooltip(
                    mumo_icon_button(
                        cards.element_id("copy-example", id),
                        I::Copy,
                        ui_text!("common.copy"),
                        ButtonSize::IconSm,
                        palette,
                    )
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                    }),
                    cards.element_id("copy-example-tip", id),
                    ui_text!("common.copy"),
                    palette,
                )),
        )
        .children(rest.iter().enumerate().map(|(i, example)| {
            div()
                .flex()
                .items_start()
                .gap(px(10.))
                .px(px(18.))
                .pt(px(12.))
                .pb(px(14.))
                .border_t_1()
                .border_color(rgba_alpha(palette.foreground, 0.10))
                .text_role(TextRole::Body)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.muted_foreground.rgb()))
                        .flex_shrink_0()
                        .child(ui_text!("messages.markdown.example_translation")),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        SelectableText::new(
                            SharedString::from(format!("{}-example-sub-{id}-{i}", cards.scope)),
                            example.text.clone(),
                        )
                        .document_order(cards.order(cards.next_inline())),
                    ),
                )
                .children(speech(i + 1, example))
        }));

    let mut card = result_card(palette, body);
    if let Some(tab_el) = tab {
        card = card.tab(tab_el);
    }
    div().child(card)
}

#[derive(Default)]
struct Inline {
    text: String,
    styles: Vec<(Range<usize>, HighlightStyle)>,
    underlines: Vec<Range<usize>>,
    code: Vec<Range<usize>>,
    links: Vec<(Range<usize>, String)>,
}

impl Inline {
    fn append(
        &mut self,
        nodes: &[MarkdownNode],
        palette: &ThemePalette,
        style: HighlightStyle,
        underline: bool,
        url: Option<&str>,
    ) {
        for node in nodes {
            match node {
                MarkdownNode::Container { kind, children } => {
                    let mut style = style;
                    let mut underline = underline;
                    let mut url = url;
                    match kind {
                        Container::Strong => style.font_weight = Some(FontWeight::BOLD),
                        Container::Emphasis => style.font_style = Some(FontStyle::Italic),
                        Container::Strikethrough => {
                            style.strikethrough = Some(StrikethroughStyle {
                                thickness: px(1.5),
                                color: None,
                            });
                        }
                        Container::Link(link) => {
                            style.color = Some(rgb(palette.primary.rgb()).into());
                            url = link.as_deref();
                        }
                        Container::Underline => underline = true,
                        _ => {}
                    }
                    self.append(children, palette, style, underline, url);
                }
                _ => {
                    let start = self.text.len();
                    match node {
                        MarkdownNode::Text(text) | MarkdownNode::FootnoteReference(text) => {
                            self.text.push_str(text)
                        }
                        MarkdownNode::Code(text) => {
                            self.text.push_str(text);
                            if start < self.text.len() {
                                self.code.push(start..self.text.len());
                            }
                        }
                        MarkdownNode::SoftBreak => self.text.push(' '),
                        MarkdownNode::HardBreak => self.text.push('\n'),
                        MarkdownNode::Task(done) => {
                            self.text.push_str(if *done { "☑ " } else { "☐ " })
                        }
                        _ => {}
                    }
                    if start < self.text.len() {
                        let range = start..self.text.len();
                        self.styles.push((range.clone(), style));
                        if underline {
                            self.underlines.push(range.clone());
                        }
                        if let Some(url) = url {
                            self.links.push((range, url.to_owned()));
                        }
                    }
                }
            }
        }
    }
}

fn inline(
    nodes: &[MarkdownNode],
    palette: &ThemePalette,
    scheme: ColorScheme,
    cards: &Examples,
) -> AnyElement {
    let id = cards.next_inline();
    let mut result = Inline::default();
    result.append(nodes, palette, HighlightStyle::default(), false, None);
    if result.code.is_empty()
        && result.links.is_empty()
        && result.underlines.is_empty()
        && result
            .styles
            .iter()
            .all(|(_, style)| *style == HighlightStyle::default())
    {
        return SelectableText::new(cards.element_id("text", id), result.text)
            .document_order(cards.order(id))
            .into_any_element();
    }
    let body: SharedString = result.text.into();
    let mono = if cfg!(windows) {
        "Consolas"
    } else if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "DejaVu Sans Mono"
    };
    let styled = StyledText::new(body.clone())
        .with_highlights(result.styles)
        .with_font_family_overrides(
            result
                .code
                .iter()
                .cloned()
                .map(|range| (range, mono.into())),
        );
    let layout = styled.layout().clone();
    let key = cards.element_id("text", id);
    let content = if result.links.is_empty() {
        SelectableStyled::new(key, body.clone(), layout.clone(), cards.order(id), styled)
            .into_any_element()
    } else {
        let links = result.links;
        let linked = InteractiveText::new(key.clone(), styled).on_click(
            links.iter().map(|(range, _)| range.clone()).collect(),
            move |index, window, cx| {
                if !TextSelection::has_selection(window, cx)
                    && let Some((_, url)) = links.get(index)
                {
                    let _ = open::that_detached(url);
                }
            },
        );
        SelectableStyled::new(key, body.clone(), layout.clone(), cards.order(id), linked)
            .into_any_element()
    };
    if result.underlines.is_empty() && result.code.is_empty() {
        return content;
    }
    let ink = rgba_alpha(palette.primary, if scheme.is_dark() { 0.60 } else { 0.35 });
    let chip = rgba_alpha(palette.foreground, 0.10);
    div()
        .relative()
        .child(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    paint_bottom_bands(&body, &layout, &result.underlines, ink, window);
                    paint_code_chips(&layout, &result.code, chip, window);
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(content)
        .into_any_element()
}

#[cfg(test)]
mod tests;
