use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, Styled, Window, div, px,
};

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{AvatarMood, AvatarVariant, ButtonSize, ButtonVariant, assistant_avatar, mumo_button},
    motion::{EASE_SETTLE, entrance, mix},
};

use super::{OnboardingView, Step};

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
                    .gap(px(14.))
                    .child(
                        div()
                            .relative()
                            .top(px(avatar_y))
                            .opacity(avatar_in)
                            .child(assistant_avatar(
                                "onboarding-welcome-avatar",
                                AvatarVariant::Ghost,
                                AvatarMood::Neutral,
                                68.,
                            )),
                    )
                    .child(
                        div()
                            .relative()
                            .top(px(mix(14.0, 0.0, title_t)))
                            .opacity(title_t)
                            .text_size(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(ui_text!("onboarding.step.welcome")),
                    ),
            )
            .child(
                div()
                    .relative()
                    .top(px(mix(14.0, 0.0, cta_t)))
                    .opacity(cta_t)
                    .child(
                        mumo_button(
                            "onboarding-welcome-continue",
                            ButtonVariant::Default,
                            ButtonSize::Lg,
                            &p,
                        )
                        .px(px(22.))
                        .child(ui_text!("onboarding.welcome.continue"))
                        .child(icon(I::ArrowRight, 15.))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.go_to_step(Step::Appearance, window, cx);
                        })),
                    ),
            )
            .into_any_element()
    }
}
