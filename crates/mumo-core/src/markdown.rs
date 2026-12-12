use pulldown_cmark::{Alignment, BlockQuoteKind, CodeBlockKind, Event, Options, Parser, Tag};
use regex::{Captures, Regex};
use std::sync::LazyLock;

use crate::language::{Language, language_of_tag};

pub use pulldown_cmark::BlockQuoteKind as AlertKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Example {
    pub tag: Option<String>,
    pub language: Option<&'static Language>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Container {
    Paragraph,
    Heading(u8),
    Quote(Option<AlertKind>),
    List(Option<u64>),
    ListItem,
    Emphasis,
    Strong,
    Strikethrough,
    Underline,
    Link(Option<String>),
    Table(Vec<Alignment>),
    TableHead,
    TableRow,
    TableCell,
    Footnote(String),
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MarkdownNode {
    Text(String),
    Code(String),
    SoftBreak,
    HardBreak,
    Rule,
    Task(bool),
    FootnoteReference(String),
    Examples(Vec<Example>),
    Container {
        kind: Container,
        children: Vec<MarkdownNode>,
    },
}

pub fn parse_markdown(text: &str, streaming: bool) -> Vec<MarkdownNode> {
    let repaired = repair_fences(if streaming {
        without_open_fence(text)
    } else {
        text
    });
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM;
    let (source, spacer) = repair_cjk_emphasis(&repaired, options);
    let clean = |text: &str| match spacer {
        Some(spacer) => text.replace(spacer, ""),
        None => text.to_owned(),
    };

    let mut stack = vec![Frame::new(FrameKind::Root)];
    for event in Parser::new_ext(&source, options) {
        match event {
            Event::Start(tag) => stack.push(Frame::new(frame_kind(tag))),
            Event::End(_) => {
                let frame = stack.pop().expect("Markdown end matches its start");
                let parent = stack.last_mut().expect("Markdown root frame");
                add_node(parent, frame.render());
            }
            Event::Text(text) | Event::DisplayMath(text) | Event::InlineMath(text) => {
                add_text(stack.last_mut().expect("Markdown root frame"), clean(&text));
            }
            Event::InlineHtml(html) => {
                let frame = stack.last_mut().expect("Markdown root frame");
                if html.trim().eq_ignore_ascii_case("<u>") && frame.allows_underline() {
                    if frame.underline.is_none() {
                        frame.underline = Some(Vec::new());
                    }
                } else if html.trim().eq_ignore_ascii_case("</u>") && frame.allows_underline() {
                    frame.close_underline();
                } else {
                    add_text(frame, clean(&html));
                }
            }
            Event::Html(html) => {
                add_text(stack.last_mut().expect("Markdown root frame"), clean(&html))
            }
            event => {
                let node = match event {
                    Event::Code(code) => MarkdownNode::Code(clean(&code)),
                    Event::SoftBreak => MarkdownNode::SoftBreak,
                    Event::HardBreak => MarkdownNode::HardBreak,
                    Event::Rule => MarkdownNode::Rule,
                    Event::TaskListMarker(done) => MarkdownNode::Task(done),
                    Event::FootnoteReference(label) => {
                        MarkdownNode::FootnoteReference(clean(&label))
                    }
                    _ => continue,
                };
                add_node(stack.last_mut().expect("Markdown root frame"), node);
            }
        }
    }
    stack.pop().expect("Markdown root frame").children
}

struct Frame {
    kind: FrameKind,
    children: Vec<MarkdownNode>,
    underline: Option<Vec<MarkdownNode>>,
}

enum FrameKind {
    Root,
    Node(Container),
    Fence(Option<String>),
    Image,
    Literal,
}

impl Frame {
    fn new(kind: FrameKind) -> Self {
        Self {
            kind,
            children: Vec::new(),
            underline: None,
        }
    }

    fn allows_underline(&self) -> bool {
        matches!(
            self.kind,
            FrameKind::Node(
                Container::Paragraph
                    | Container::Heading(_)
                    | Container::Emphasis
                    | Container::Strong
                    | Container::Strikethrough
                    | Container::Link(_)
                    | Container::TableCell
            )
        )
    }

    fn close_underline(&mut self) {
        if let Some(children) = self.underline.take() {
            self.children.push(MarkdownNode::Container {
                kind: Container::Underline,
                children,
            });
        }
    }

    fn render(mut self) -> MarkdownNode {
        self.close_underline();
        match self.kind {
            FrameKind::Node(Container::Quote(None)) => {
                let alert = take_alert(&mut self.children);
                MarkdownNode::Container {
                    kind: Container::Quote(alert),
                    children: self.children,
                }
            }
            FrameKind::Node(kind) => MarkdownNode::Container {
                kind,
                children: self.children,
            },
            FrameKind::Fence(tag) => {
                let text = plain_text(&self.children);
                let text = text.strip_suffix('\n').unwrap_or(&text).to_owned();
                let language = tag.as_deref().and_then(language_of_tag);
                MarkdownNode::Examples(vec![Example {
                    tag,
                    language,
                    text,
                }])
            }
            FrameKind::Image | FrameKind::Literal | FrameKind::Root => {
                MarkdownNode::Text(plain_text(&self.children))
            }
        }
    }
}

fn frame_kind(tag: Tag<'_>) -> FrameKind {
    let kind = match tag {
        Tag::Paragraph => Container::Paragraph,
        Tag::Heading { level, .. } => Container::Heading(level as u8),
        Tag::BlockQuote(alert) => Container::Quote(alert),
        Tag::CodeBlock(code) => {
            return FrameKind::Fence(match code {
                CodeBlockKind::Fenced(info) => info.split_whitespace().next().map(str::to_owned),
                CodeBlockKind::Indented => None,
            });
        }
        Tag::HtmlBlock => return FrameKind::Literal,
        Tag::List(start) => Container::List(start),
        Tag::Item => Container::ListItem,
        Tag::FootnoteDefinition(label) => Container::Footnote(label.to_string()),
        Tag::Table(alignments) => Container::Table(alignments),
        Tag::TableHead => Container::TableHead,
        Tag::TableRow => Container::TableRow,
        Tag::TableCell => Container::TableCell,
        Tag::Emphasis => Container::Emphasis,
        Tag::Strong => Container::Strong,
        Tag::Strikethrough => Container::Strikethrough,
        Tag::Link { dest_url, .. } => {
            Container::Link(safe_link(&dest_url).then(|| dest_url.to_string()))
        }
        Tag::Image { .. } => return FrameKind::Image,
        _ => Container::Other,
    };
    FrameKind::Node(kind)
}

fn add_text(frame: &mut Frame, suffix: String) {
    let children = frame.underline.as_mut().unwrap_or(&mut frame.children);
    if let Some(MarkdownNode::Text(previous)) = children.last_mut() {
        previous.push_str(&suffix);
    } else {
        children.push(MarkdownNode::Text(suffix));
    }
}

fn add_node(frame: &mut Frame, mut node: MarkdownNode) {
    let children = frame.underline.as_mut().unwrap_or(&mut frame.children);
    if let MarkdownNode::Examples(run) = &mut node
        && let Some(MarkdownNode::Examples(previous)) = children.last_mut()
        && previous[0].tag != run[0].tag
    {
        previous.append(run);
    } else {
        children.push(node);
    }
}

fn plain_text(children: &[MarkdownNode]) -> String {
    let mut text = String::new();
    for child in children {
        match child {
            MarkdownNode::Text(fragment) | MarkdownNode::Code(fragment) => text.push_str(fragment),
            MarkdownNode::SoftBreak | MarkdownNode::HardBreak => text.push('\n'),
            MarkdownNode::Container { children, .. } => text.push_str(&plain_text(children)),
            _ => {}
        }
    }
    text
}

fn safe_link(destination: &str) -> bool {
    destination.split_once(':').is_some_and(|(scheme, _)| {
        ["http", "https", "mailto"]
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(scheme))
    })
}

fn take_alert(children: &mut Vec<MarkdownNode>) -> Option<BlockQuoteKind> {
    let MarkdownNode::Container {
        kind: Container::Paragraph,
        children: paragraph,
    } = children.first_mut()?
    else {
        return None;
    };
    let MarkdownNode::Text(first) = paragraph.first_mut()? else {
        return None;
    };
    let close = first.strip_prefix("[!")?.find(']')? + 2;
    let alert = match first[2..close].to_ascii_lowercase().as_str() {
        "note" => BlockQuoteKind::Note,
        "tip" => BlockQuoteKind::Tip,
        "important" => BlockQuoteKind::Important,
        "warning" => BlockQuoteKind::Warning,
        "caution" => BlockQuoteKind::Caution,
        _ => return None,
    };
    *first = first[close + 1..]
        .trim_start_matches([' ', '\t'])
        .to_owned();
    if first.is_empty() {
        paragraph.remove(0);
        if matches!(paragraph.first(), Some(MarkdownNode::SoftBreak)) {
            paragraph.remove(0);
        }
    }
    if paragraph.is_empty() {
        children.remove(0);
    }
    Some(alert)
}

pub fn without_open_fence(text: &str) -> &str {
    static PARTIAL_ALERT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^>\s*\[!?[A-Za-z]*\]?$").unwrap());
    let line = text.rsplit('\n').next().unwrap_or_default();
    if matches!(line, "`" | "``") || PARTIAL_ALERT.is_match(line) {
        &text[..text.len() - line.len()]
    } else {
        text
    }
}

pub fn repair_fences(text: &str) -> String {
    static GLUED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"```[ \t]*```([a-zA-Z][a-zA-Z0-9_-]{0,14})(\s|$)").unwrap());
    let split = GLUED.replace_all(text, |captures: &Captures<'_>| {
        if language_of_tag(&captures[1]).is_some() {
            format!("```\n```{}{}", &captures[1], &captures[2])
        } else {
            captures[0].to_owned()
        }
    });
    let mut output = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for line in split.split('\n') {
        let leading = line.trim_start_matches([' ', '\t']);
        let indentation = &line[..line.len() - leading.len()];
        let delimiter = leading.chars().next().unwrap_or_default();
        let width = if matches!(delimiter, '`' | '~') {
            leading
                .bytes()
                .take_while(|byte| *byte == delimiter as u8)
                .count()
        } else {
            0
        };
        if let Some((open_delimiter, open_width)) = fence {
            if delimiter == open_delimiter && width >= open_width {
                let rest = &leading[width..];
                if rest.trim().is_empty() {
                    fence = None;
                } else if open_delimiter == '`' && open_width == 3 && width == 3 {
                    if let Some((tag, body)) = language_fence(rest) {
                        output.extend(["```".into(), format!("{indentation}```{tag}")]);
                        if let Some(body) = body {
                            output.push(body.to_owned());
                        }
                        continue;
                    }
                    if !rest.trim_start().starts_with('`') {
                        output.extend([
                            format!("{indentation}```"),
                            String::new(),
                            rest.trim_start().to_owned(),
                        ]);
                        fence = None;
                        continue;
                    }
                }
            } else if open_delimiter == '`'
                && open_width == 3
                && let Some(code) = line.trim_end_matches([' ', '\t']).strip_suffix("```")
                && !code.contains("```")
                && code.ends_with(|ch: char| !ch.is_whitespace() && ch != '`')
            {
                output.extend([code.to_owned(), "```".into(), String::new()]);
                fence = None;
                continue;
            }
        } else if width >= 3 {
            let rest = &leading[width..];
            if width == 3
                && delimiter == '`'
                && let Some((tag, Some(body))) = language_fence(rest)
            {
                output.extend([format!("{indentation}```{tag}"), body.into()]);
                fence = Some((delimiter, width));
                continue;
            }
            if delimiter == '~' || !rest.contains('`') {
                fence = Some((delimiter, width));
            }
        } else if let Some((prose, rest)) = line.split_once("```")
            && prose.ends_with(|ch: char| !ch.is_whitespace() && ch != '`')
            && let Some((tag, body)) = language_fence(rest)
        {
            output.extend([prose.into(), String::new(), format!("```{tag}")]);
            if let Some(body) = body {
                output.push(body.into());
            }
            fence = Some(('`', 3));
            continue;
        }
        output.push(line.to_owned());
    }
    output.join("\n")
}

fn language_fence(rest: &str) -> Option<(&str, Option<&str>)> {
    let tag_end = rest.find([' ', '\t']).unwrap_or(rest.len());
    let (tag, body) = rest.split_at(tag_end);
    if tag.len() > 15
        || !tag.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        || !tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        || language_of_tag(tag).is_none()
    {
        return None;
    }
    let body = body.trim_start_matches([' ', '\t']);
    if body.contains("```") || body.starts_with('`') {
        return None;
    }
    Some((tag, (!body.is_empty()).then_some(body)))
}

fn repair_cjk_emphasis(
    source: &str,
    options: Options,
) -> (std::borrow::Cow<'_, str>, Option<char>) {
    static CJK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}]").unwrap());
    static PUNCT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{Punctuation}\p{Symbol}]").unwrap());
    let mut positions = Vec::new();
    let matches = |expression: &Regex, value: Option<char>| {
        value.is_some_and(|character| expression.is_match(character.encode_utf8(&mut [0; 4])))
    };
    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        let Event::Text(literal) = event else {
            continue;
        };
        let raw = &source[range.clone()];
        if raw != literal.as_ref()
            || !matches!(
                raw.as_bytes(),
                [b'*']
                    | [b'*', b'*']
                    | [b'*', b'*', b'*']
                    | [b'_']
                    | [b'_', b'_']
                    | [b'_', b'_', b'_']
            )
        {
            continue;
        }
        let before = source[..range.start].chars().next_back();
        let after = source[range.end..].chars().next();
        if matches(&CJK, before) && matches(&PUNCT, after) {
            positions.push(range.start);
        } else if matches(&PUNCT, before) && matches(&CJK, after) {
            positions.push(range.end);
        }
    }
    positions.sort_unstable();
    positions.dedup();
    let spacer = ['\u{200a}', '\u{2009}', '\u{202f}']
        .into_iter()
        .find(|spacer| !source.contains(*spacer));
    if let Some(spacer) = spacer
        && !positions.is_empty()
    {
        let mut out = String::with_capacity(source.len() + positions.len() * spacer.len_utf8());
        let mut cursor = 0;
        for position in positions {
            out.push_str(&source[cursor..position]);
            out.push(spacer);
            cursor = position;
        }
        out.push_str(&source[cursor..]);
        (out.into(), Some(spacer))
    } else {
        (source.into(), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_and_groups_language_examples() {
        let text = "Examples。```en First\n```ja 最初\n```\n```en\nSecond\n```";
        let nodes = parse_markdown(text, false);
        let MarkdownNode::Examples(first) = &nodes[1] else {
            panic!("{nodes:?}")
        };
        assert_eq!(
            first
                .iter()
                .map(|item| item.text.as_str())
                .collect::<Vec<_>>(),
            ["First", "最初"]
        );
        assert_eq!(first[1].language.unwrap().code, "ja");
        let MarkdownNode::Examples(second) = &nodes[2] else {
            panic!("{nodes:?}")
        };
        assert_eq!(second[0].text, "Second");
    }

    #[test]
    fn understands_cjk_emphasis_and_safe_inline_content() {
        let nodes = parse_markdown(
            "前**（日本語）**後。<u>強調</u> ![alt](https://example.com/pixel) [link](file:///secret)",
            false,
        );
        let repr = format!("{nodes:?}");
        assert!(repr.contains("kind: Strong"), "{repr}");
        assert!(repr.contains("kind: Underline"), "{repr}");
        assert!(plain_text(&nodes).contains("alt"), "{repr}");
        assert!(!repr.contains("https://example.com"));
        assert!(repr.contains("Link(None)"), "{repr}");
        assert_eq!(without_open_fence("text\n> [!TI"), "text\n");
    }

    #[test]
    fn recognizes_case_insensitive_alerts_and_preserves_code_fences() {
        let nodes = parse_markdown(
            "> [!tip]\n> Read this.\n\n````rust\nlet content = \"```\";\n````",
            false,
        );
        assert!(
            matches!(
                &nodes[0],
                MarkdownNode::Container {
                    kind: Container::Quote(Some(AlertKind::Tip)),
                    ..
                }
            ),
            "{nodes:?}"
        );
        let MarkdownNode::Examples(examples) = &nodes[1] else {
            panic!("{nodes:?}")
        };
        assert_eq!(examples[0].text, "let content = \"```\";");
    }
}
