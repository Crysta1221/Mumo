use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, Styled, Window, div, px, rgb,
};

use crate::{
    components::{ButtonSize, ButtonVariant, mumo_button},
    motion::{EASE_SETTLE, entrance, mix},
};

use super::OnboardingView;

impl OnboardingView {
    pub(super) fn render_welcome(
        &self,
        now: Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let start = self.welcome_started_at;

        // Wait invisibly until the window is revealed so the avatar-only phase isn't missed.
        let (avatar_in, avatar_lift, title_t, cta_t) = if start.is_some() {
            // 1) Avatar fades in centered (180ms..700ms), holds alone (~400ms), then glides up (1100ms..1720ms).
            let avatar_in = entrance(
                start,
                now,
                Duration::from_millis(180),
                Duration::from_millis(520),
                EASE_SETTLE,
                window,
                cx,
            );
            let avatar_lift = entrance(
                start,
                now,
                Duration::from_millis(1100),
                Duration::from_millis(620),
                EASE_SETTLE,
                window,
                cx,
            );
            // 2) Title reveals as the avatar glides up (1260ms..1800ms).
            let title_t = entrance(
                start,
                now,
                Duration::from_millis(1260),
                Duration::from_millis(540),
                EASE_SETTLE,
                window,
                cx,
            );
            // 3) Continue button reveals a beat after the title settles (1920ms..2440ms).
            let cta_t = entrance(
                start,
                now,
                Duration::from_millis(1920),
                Duration::from_millis(520),
                EASE_SETTLE,
                window,
                cx,
            );
            (avatar_in, avatar_lift, title_t, cta_t)
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        let avatar_y = mix(50.0, 0.0, avatar_lift);

        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(28.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(19.))
                    .child(
                        div()
                            .relative()
                            .top(px(avatar_y))
                            .opacity(avatar_in)
                            .child(super::art::render_art(super::art::OnboardingArt::Welcome)),
                    )
                    .child(
                        div()
                            .relative()
                            .top(px(mix(14.0, 0.0, title_t)))
                            .opacity(title_t)
                            .flex()
                            .flex_col()
                            .items_center()
                            .text_center()
                            .gap(px(7.))
                            .child(
                                div()
                                    .text_role(TextRole::HeroHeading)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(ui_text!("onboarding.step.welcome")),
                            )
                            .child(
                                div()
                                    .text_role(TextRole::UiBody)
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child(ui_text!("onboarding.welcome.description")),
                            ),
                    ),
            )
            .child(
                div()
                    .opacity(cta_t)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        mumo_button(
                            "onboarding-welcome-continue",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .min_w(px(160.))
                        .disabled(cta_t == 0.)
                        .text_label(ui_text!("onboarding.welcome.continue"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.advance(window, cx);
                        })),
                    )
                    .child(
                        mumo_button(
                            "onboarding-welcome-skip",
                            ButtonVariant::Link,
                            ButtonSize::Sm,
                            &p,
                        )
                        .disabled(cta_t == 0.)
                        .text_label(ui_text!("onboarding.welcome.skip"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.skip_setup(window, cx);
                        })),
                    ),
            )
            .into_any_element()
    }
}
