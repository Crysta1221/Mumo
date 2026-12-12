use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::theme::{ColorScheme, DEFAULT_THEME_ID, PRESETS};
use serde_json::{Value, json};

use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon_weighted},
    motion::{hover_bg, rgba_alpha},
    settings::{
        SettingsChange, Swatch, ThemeSwatches, mode_preview,
        parts::{group_surface, surface_border},
    },
};

use super::OnboardingView;

impl OnboardingView {
    pub(super) fn render_appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let settings = self.store.snapshot();
        let active_mode = settings.theme.as_str();
        let active_preset_id = settings
            .extra
            .get("themeId")
            .and_then(Value::as_str)
            .unwrap_or(DEFAULT_THEME_ID);

        let active_preset = PRESETS
            .iter()
            .find(|preset| preset.id == active_preset_id)
            .copied()
            .unwrap_or(PRESETS[0]);
        let swatches = ThemeSwatches {
            light: Swatch::from_palette(&active_preset.palette(ColorScheme::Light)),
            dark: Swatch::from_palette(&active_preset.palette(ColorScheme::Dark)),
        };

        let modes = [
            ("system", ui_text!("onboarding.appearance.system")),
            ("light", ui_text!("onboarding.appearance.light")),
            ("dark", ui_text!("onboarding.appearance.dark")),
        ];

        let cards = div()
            .grid()
            .grid_cols(3)
            .gap(px(12.))
            .p(px(12.))
            .w_full()
            .children(modes.into_iter().map(|(mode_id, label)| {
                let selected = active_mode == mode_id
                    || (mode_id == "system" && active_mode != "light" && active_mode != "dark");
                let hover = hover_bg(&p);
                let border_color = if selected {
                    rgb(p.primary.rgb()).into()
                } else {
                    surface_border(&p)
                };
                let bg = if selected {
                    rgba_alpha(p.primary, 0.10)
                } else {
                    rgba_alpha(p.card, 0.65)
                };
                div()
                    .id(gpui_kit::SharedString::from(format!("ob-mode-card-{mode_id}")))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(if selected { px(7.) } else { px(8.) })
                    .rounded(px(18.))
                    .when_else(selected, |d| d.border_2(), |d| d.border_1())
                    .border_color(border_color)
                    .bg(bg)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.patch_settings(SettingsChange::Theme, |s| {
                            s.theme = mode_id.to_owned();
                        }, cx);
                    }))
                    .child(mode_preview(mode_id, swatches, &p))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(4.))
                            .pb(px(2.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label)
                            .when(selected, |row| {
                                row.child(
                                    div()
                                        .text_color(rgb(p.primary.rgb()))
                                        .child(icon_weighted(I::CheckCircle, 16., PhosphorWeight::Fill)),
                                )
                            }),
                    )
            }));

        let preset_row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(16.))
            .py(px(10.))
            .border_t_1()
            .border_color(surface_border(&p))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(12.))
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(ui_text!("onboarding.appearance.color")),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .children(PRESETS.iter().copied().map(|preset| {
                        let selected = preset.id == active_preset_id;
                        let dot_color = preset.palette(self.scheme).primary;
                        let hover = hover_bg(&p);
                        div()
                            .id(gpui_kit::SharedString::from(format!(
                                "ob-preset-swatch-{}",
                                preset.id
                            )))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .h(px(28.))
                            .pl(px(6.))
                            .pr(px(10.))
                            .rounded_full()
                            .border_1()
                            .border_color(if selected {
                                rgb(p.primary.rgb()).into()
                            } else {
                                surface_border(&p)
                            })
                            .when(selected, |d| d.bg(rgba_alpha(p.primary, 0.14)))
                            .text_size(px(12.))
                            .font_weight(if selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(rgb(if selected {
                                p.foreground.rgb()
                            } else {
                                p.muted_foreground.rgb()
                            }))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover).text_color(rgb(p.foreground.rgb())))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.patch_settings(SettingsChange::Theme, |s| {
                                    s.extra.insert("themeId".into(), json!(preset.id));
                                }, cx);
                            }))
                            .child(
                                div()
                                    .w(px(14.))
                                    .h(px(14.))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(rgb(dot_color.rgb())),
                            )
                            .child(preset.name)
                    })),
            );

        group_surface(&p)
            .child(cards)
            .child(preset_row)
            .into_any_element()
    }
}
