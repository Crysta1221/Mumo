use crate::typography::{TextRole, TextRoleExt};
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, Styled, Window, div, px, rgb,
};

use crate::{
    components::{
        AvatarMood, AvatarVariant, ButtonSize, ButtonVariant, assistant_avatar, mumo_button,
    },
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
                    .gap(px(19.))
                    .child(div().relative().top(px(avatar_y)).opacity(avatar_in).child(
                        assistant_avatar(
                            "onboarding-welcome-avatar",
                            AvatarVariant::Ghost,
                            AvatarMood::Neutral,
                            68.,
                        ),
                    ))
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
                    .relative()
                    .top(px(mix(14.0, 0.0, cta_t)))
                    .opacity(cta_t)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div().flex().gap(px(4.)).children(
                            crate::i18n::locales()
                                .iter()
                                .enumerate()
                                .map(|(index, locale)| {
                                    let active = locale.id == crate::i18n::current_locale_id();
                                    mumo_button(
                                        ("onboarding-locale", index),
                                        if active {
                                            ButtonVariant::Secondary
                                        } else {
                                            ButtonVariant::Ghost
                                        },
                                        ButtonSize::Sm,
                                        &p,
                                    )
                                    .disabled(cta_t == 0.)
                                    .child(locale.name)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.draft.extra.insert(
                                                "uiLocale".into(),
                                                serde_json::json!(locale.id),
                                            );
                                            crate::i18n::set_locale(locale.id);
                                            cx.notify();
                                        },
                                    ))
                                }),
                        ),
                    )
                    .child(
                        mumo_button(
                            "onboarding-welcome-continue",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .min_w(px(132.))
                        .disabled(cta_t == 0.)
                        .child(ui_text!("onboarding.welcome.continue"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.go_to_step(Step::Appearance, window, cx);
                        })),
                    ),
            )
            .into_any_element()
    }
}
