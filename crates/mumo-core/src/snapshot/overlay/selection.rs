use std::ops::Range;

use super::super::patch::Patch;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TextPosition {
    pub patch: usize,
    /// UTF-8 byte boundary in the text laid out on screen.
    pub offset: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Selection {
    Range {
        anchor: TextPosition,
        head: TextPosition,
    },
    All,
}

impl Selection {
    pub fn span(self, patch: usize, len: usize) -> Range<usize> {
        match self {
            Self::All => 0..len,
            Self::Range { anchor, head } => {
                let (first, last) = (anchor.min(head), anchor.max(head));
                if patch < first.patch || patch > last.patch {
                    return 0..0;
                }
                let start = if patch == first.patch {
                    first.offset
                } else {
                    0
                };
                let end = if patch == last.patch {
                    last.offset
                } else {
                    len
                };
                start..end
            }
        }
    }

    pub fn remap(self, previous: &[Patch], next: &[Patch]) -> Option<Self> {
        let Self::Range { anchor, head } = self else {
            return Some(self);
        };
        let remap = |mut position: TextPosition| {
            let before = previous.get(position.patch)?;
            position.patch = next.iter().position(|after| {
                (after.x, after.y) == (before.x, before.y)
                    && after.source == before.source
                    && after.text == before.text
                    && after.rendered == before.rendered
            })?;
            Some(position)
        };
        Some(Self::Range {
            anchor: remap(anchor)?,
            head: remap(head)?,
        })
    }

    pub fn text(self, patches: &[Patch]) -> Option<String> {
        let selected = patches
            .iter()
            .enumerate()
            .filter_map(|(index, patch)| {
                if self == Self::All {
                    return (!patch.rendered.is_empty()).then_some(patch.text.as_str());
                }
                let span = self.span(index, patch.rendered.len());
                if span.is_empty() {
                    return None;
                }
                let source = source_offset(patch, span.start).zip(source_offset(patch, span.end));
                match source {
                    Some((start, end)) => patch.text.get(start..end),
                    None => patch.rendered.get(span),
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        (!selected.is_empty()).then_some(selected)
    }
}

/// Undo soft wraps and the preview ellipsis when mapping a selection back to the translation.
fn source_offset(patch: &Patch, mut offset: usize) -> Option<usize> {
    let mut remaining = patch.text.as_str();
    for line in patch.rendered.split('\n') {
        remaining = remaining.trim_start();
        let visible = if remaining.starts_with(line) {
            line
        } else {
            line.strip_suffix('…')
                .filter(|&prefix| remaining.starts_with(prefix))?
        };
        if offset <= line.len() {
            return Some(patch.text.len() - remaining.len() + offset.min(visible.len()));
        }
        offset -= line.len() + 1;
        remaining = &remaining[visible.len()..];
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_the_original_translation_without_soft_breaks_or_preview_dots() {
        let mut patch = Patch::status("Open the settings to continue", 90);
        patch.rendered = "Open the\nsettings…".into();
        let selection = Selection::Range {
            anchor: TextPosition {
                patch: 0,
                offset: patch.rendered.len(),
            },
            head: TextPosition {
                patch: 0,
                offset: 5,
            },
        };
        assert_eq!(
            selection.text(std::slice::from_ref(&patch)).as_deref(),
            Some("the settings")
        );
        assert_eq!(
            Selection::All.text(&[patch]).as_deref(),
            Some("Open the settings to continue")
        );
    }
}
