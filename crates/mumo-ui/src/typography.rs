use gpui_kit::{Font, FontFallbacks, Styled, font, px};

/// Application UI type scale. Icons, system chrome, and original document glyphs are separate.
#[derive(Clone, Copy)]
pub enum TextRole {
    InteractiveItem,
    Helper,
    CompactBadge,
    Body,
    SupportingProse,
    ResultBullet,
    UiBody,
    Secondary,
    Label,
    Caption,
    ControlCompact,
    Control,
    Tooltip,
    SmallHeading,
    PageHeading,
    HeroHeading,
    SectionHeading,
    QuizPrompt,
    StepHeading,
    CardTab,
    Lead,
    Subheading,
}

impl TextRole {
    const fn metrics(self) -> (f32, f32) {
        match self {
            Self::InteractiveItem => (14., 21.),
            Self::Helper => (12., 17.),
            Self::CompactBadge => (11., 15.),
            Self::Body => (16., 24.),
            Self::SupportingProse => (15., 24.),
            Self::ResultBullet => (14., 24.),
            Self::UiBody => (14., 21.),
            Self::Secondary => (13., 20.),
            Self::Label => (12., 18.),
            Self::Caption => (11., 17.),
            Self::ControlCompact => (12., 16.),
            Self::Control => (14., 20.),
            Self::Tooltip => (12., 16.),
            Self::SmallHeading => (17., 24.),
            Self::PageHeading => (20., 28.),
            Self::HeroHeading => (26., 34.),
            Self::SectionHeading => (16., 22.),
            Self::QuizPrompt => (17., 30.),
            Self::StepHeading => (21., 28.),
            Self::CardTab => (13., 20.),
            Self::Lead => (15., 22.),
            Self::Subheading => (18., 25.),
        }
    }

    pub const fn size(self) -> f32 {
        self.metrics().0
    }

    pub const fn line_height(self) -> f32 {
        self.metrics().1
    }

    /// Apply to the text container itself, including inside buttons that reset line height.
    pub fn apply<T: Styled>(self, element: T) -> T {
        self.apply_scaled(element, 1.)
    }

    pub fn apply_scaled<T: Styled>(self, element: T, scale: f32) -> T {
        element
            .text_size(px(self.size() * scale))
            .line_height(px(self.line_height() * scale))
    }
}

pub trait TextRoleExt: Styled {
    fn text_role(self, role: TextRole) -> Self {
        role.apply(self)
    }
}

impl<T: Styled> TextRoleExt for T {}

pub fn ui_font() -> Font {
    Font {
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            "Yu Gothic UI".into(),
            "Meiryo UI".into(),
            "Noto Sans CJK JP".into(),
        ])),
        ..font("Figtree")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{div, relative};

    #[test]
    fn roles_set_absolute_line_height_over_compact_controls() {
        for (role, size, line_height) in [
            (TextRole::InteractiveItem, 14., 21.),
            (TextRole::Helper, 12., 17.),
            (TextRole::CompactBadge, 11., 15.),
            (TextRole::Body, 16., 24.),
            (TextRole::SupportingProse, 15., 24.),
            (TextRole::ResultBullet, 14., 24.),
            (TextRole::CardTab, 13., 20.),
        ] {
            let mut element = div().line_height(relative(1.)).text_role(role);
            let text = &element.style().text;
            assert_eq!(text.font_size, Some(px(size).into()));
            assert_eq!(text.line_height, Some(px(line_height).into()));
        }
    }

    #[test]
    fn scaled_text_keeps_size_and_line_height_in_sync() {
        let mut element = TextRole::Tooltip.apply_scaled(div(), 0.75);
        let text = &element.style().text;
        assert_eq!(text.font_size, Some(px(9.).into()));
        assert_eq!(text.line_height, Some(px(12.).into()));
    }
}
