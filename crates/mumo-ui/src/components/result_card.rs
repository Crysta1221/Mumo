use crate::typography::{TextRole, TextRoleExt};
use gpui_kit::{
    AnyElement, App, FontWeight, Hsla, IntoElement, ParentElement, PathBuilder, RenderOnce,
    SharedString, Styled, Window, canvas, div, point, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::theme::ThemePalette;

const FILLET_PX: f32 = 10.0;
// Quarter-circle cubic Bezier handle factor: 4 * (sqrt(2) - 1) / 3.
const CIRCLE_KAPPA: f32 = 0.552_284_8;

/// Mumo `ResultCard` container:
/// `rounded-[1.125rem] bg-secondary` with optional top-left tab strip and a `10x10px` concave inverse fillet.
#[derive(IntoElement)]
pub struct ResultCard {
    tab: Option<AnyElement>,
    palette: ThemePalette,
    actions: Vec<AnyElement>,
    body: AnyElement,
}

pub fn result_card(palette: &ThemePalette, body: impl IntoElement) -> ResultCard {
    ResultCard {
        tab: None,
        palette: *palette,
        actions: Vec::new(),
        body: body.into_any_element(),
    }
}

impl ResultCard {
    /// Tab text inherits the shared CardTab role; callers supply only content and layout.
    pub fn tab(mut self, tab: impl IntoElement) -> Self {
        self.tab = Some(tab.into_any_element());
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        let s: SharedString = label.into();
        if !s.is_empty() {
            let fg: Hsla = rgb(self.palette.secondary_foreground.rgb()).into();
            self.tab = Some(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg)
                    .child(s)
                    .into_any_element(),
            );
        }
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }

    pub fn actions(mut self, actions: impl IntoIterator<Item = AnyElement>) -> Self {
        self.actions.extend(actions);
        self
    }
}

impl RenderOnce for ResultCard {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let card_bg: Hsla = rgb(self.palette.secondary.rgb()).into();
        let tab_fg: Hsla = rgb(self.palette.secondary_foreground.rgb()).into();
        let has_tab = self.tab.is_some();
        let has_actions = !self.actions.is_empty();

        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .when(has_tab || has_actions, |outer| {
                outer.child(
                    div()
                        .flex()
                        .items_end()
                        .justify_between()
                        .w_full()
                        .min_w_0()
                        .child(div().flex().min_w_0().items_end().when_some(
                            self.tab,
                            |row, tab| {
                                row.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .min_h(px(30.))
                                        .text_role(TextRole::CardTab)
                                        .px(px(14.))
                                        .rounded_tl(px(12.))
                                        .rounded_tr(px(12.))
                                        .bg(card_bg)
                                        .text_color(tab_fg)
                                        .child(tab),
                                )
                                .child(concave_fillet(card_bg))
                            },
                        ))
                        .when(has_actions, |row| {
                            row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .justify_end()
                                    .gap(px(4.))
                                    .pb(px(3.))
                                    .children(self.actions),
                            )
                        }),
                )
            })
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .bg(card_bg)
                    .overflow_hidden()
                    .when(has_tab, |card| {
                        card.rounded_bl(px(18.))
                            .rounded_br(px(18.))
                            .rounded_tr(px(18.))
                    })
                    .when(!has_tab, |card| card.rounded(px(18.)))
                    .child(self.body),
            )
    }
}

/// Paint the `10x10px` quarter-circle concave inverse fillet connecting a label tab's right edge to the card top.
fn concave_fillet(fill_color: Hsla) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let mut builder = PathBuilder::fill();
            let top_left = bounds.origin;
            let bottom_left = point(bounds.origin.x, bounds.origin.y + bounds.size.height);
            let bottom_right = point(
                bounds.origin.x + bounds.size.width,
                bounds.origin.y + bounds.size.height,
            );
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let ctrl1 = point(bounds.origin.x, bounds.origin.y + px(h * CIRCLE_KAPPA));
            let ctrl2 = point(
                bounds.origin.x + px(w * (1.0 - CIRCLE_KAPPA)),
                bounds.origin.y + bounds.size.height,
            );
            builder.move_to(bottom_left);
            builder.line_to(top_left);
            builder.cubic_bezier_to(bottom_right, ctrl1, ctrl2);
            builder.close();
            if let Ok(path) = builder.build() {
                window.paint_path(path, fill_color);
            }
        },
    )
    .w(px(FILLET_PX))
    .h(px(FILLET_PX))
    .flex_shrink_0()
    .into_any_element()
}
