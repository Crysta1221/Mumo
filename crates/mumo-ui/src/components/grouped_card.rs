use gpui_kit::{Styled, px};

pub(crate) const SETTINGS_CARD_RADIUS: f32 = 18.;

/// GPUI clips overflow to a rectangle. Round the row that paints the background,
/// not just the surrounding group, and inset it by the group's 1 px border.
pub(crate) trait GroupedCardRow: Styled + Sized {
    fn grouped_corners(self, index: usize, count: usize) -> Self {
        let (top, bottom) = row_edges(index, count);
        let radius = px(SETTINGS_CARD_RADIUS - 1.);
        let row = if top { self.rounded_t(radius) } else { self };
        if bottom { row.rounded_b(radius) } else { row }
    }
}

impl<T: Styled> GroupedCardRow for T {}

fn row_edges(index: usize, count: usize) -> (bool, bool) {
    (index == 0 && count > 0, index < count && index + 1 == count)
}

#[cfg(test)]
mod tests;
