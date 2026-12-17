use gpui_kit::{
    Anchor, AnyElement, Context, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::theme::{DEFAULT_THEME_ID, PRESETS};
use serde_json::{Value, json};

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{ButtonSize, ButtonVariant, SelectOption, mumo_button, mumo_select, with_tooltip},
    settings::{
        SettingsChange,
        parts::{group_row, group_surface, row_copy},
    },
};

use super::OnboardingView;

impl OnboardingView {
    pub(super) fn render_appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mode = match self.draft.theme.as_str() {
            mode @ ("light" | "dark") => mode,
            _ => "system",
        };
        let active_id = self
            .draft
            .extra
            .get("themeId")
            .and_then(Value::as_str)
            .unwrap_or(DEFAULT_THEME_ID);
        let brightness = ui_text!("onboarding.appearance.brightness");
        let select = mumo_select(
            "ob-brightness",
            vec![
                SelectOption::new("system", ui_text!("onboarding.appearance.system")),
                SelectOption::new("light", ui_text!("onboarding.appearance.light")),
                SelectOption::new("dark", ui_text!("onboarding.appearance.dark")),
            ],
            mode,
            &p,
            self.scheme,
        )
        .min_w(142.)
        .anchor(Anchor::TopRight)
        .accessibility_label(brightness)
        .on_change(cx.listener(|this, value: &String, _, cx| {
            this.patch_settings(SettingsChange::Theme, |s| s.theme.clone_from(value), cx);
        }));

        let samples = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .children(PRESETS.into_iter().map(|preset| {
                let selected = preset.id == active_id;
                let sample = preset.palette(self.scheme);
                let dot = div()
                    .size(px(24.))
                    .rounded_full()
                    .bg(rgb(sample.primary.rgb()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(selected, |d| {
                        d.text_color(rgb(sample.primary_foreground.rgb()))
                            .child(icon(I::Check, 16.))
                    });
                let button = mumo_button(
                    SharedString::from(format!("ob-preset-swatch-{}", preset.id)),
                    ButtonVariant::Ghost,
                    ButtonSize::Icon,
                    &p,
                )
                .accessibility_label(crate::preferences::theme_label(&preset))
                .aria_toggled(selected.into())
                .child(
                    div()
                        .size(px(32.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(selected, |d| {
                            d.border_2().border_color(rgb(sample.primary.rgb()))
                        })
                        .child(dot),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.patch_settings(
                        SettingsChange::Theme,
                        |s| {
                            s.extra.insert("themeId".into(), json!(preset.id));
                        },
                        cx,
                    );
                }));
                with_tooltip(
                    button,
                    SharedString::from(format!("ob-preset-tip-{}", preset.id)),
                    crate::preferences::theme_label(&preset),
                    &p,
                )
            }));

        group_surface(&p)
            .child(
                group_row(&p, false)
                    .child(row_copy(brightness, None, &p))
                    .child(select),
            )
            .child(
                group_row(&p, true)
                    .child(row_copy(ui_text!("onboarding.appearance.color"), None, &p))
                    .child(samples),
            )
            .into_any_element()
    }
}
