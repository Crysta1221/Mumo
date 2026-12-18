use super::*;
use crate::typography::{TextRole, TextRoleExt};
use crate::{
    components::button::row_button,
    settings::parts::{SETTINGS_CARD_RADIUS, settings_subpage_frame},
};
use gpui_kit::Hsla;

impl SettingsView {
    pub(in crate::settings) fn appearance_page(
        &mut self,
        settings: &SettingsFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.appearance.is_none() {
            self.appearance = Some(AppearanceState::new(settings, window, cx));
        }
        if self
            .appearance
            .as_ref()
            .is_some_and(|st| st.theme_page_open)
        {
            return self.theme_page(settings, cx);
        }

        let p = self.palette;
        let scheme = self.scheme;
        let mode_choice = appearance_setting(settings);
        let active = active_theme(settings, scheme);
        let active_label = ui_fmt!("settings.appearance.active_theme", name = active.name);
        let swatches = ThemeSwatches {
            light: Swatch::from_palette(&theme_palette(settings, ColorScheme::Light)),
            dark: Swatch::from_palette(&theme_palette(settings, ColorScheme::Dark)),
        };
        let st = self.appearance.as_ref().expect("appearance state");

        // 1. Light / Dark / System mode preview choice cards
        let mode_cards = div().grid().grid_cols(3).gap(px(12.)).p(px(16.)).children(
            [
                ("system", ui_text!("settings.appearance.system")),
                ("light", ui_text!("settings.appearance.light")),
                ("dark", ui_text!("settings.appearance.dark")),
            ]
            .into_iter()
            .map(|(val, label)| {
                let selected = mode_choice == val;
                let value_owned = val.to_owned();
                gpui_kit::base::Button::new(SharedString::from(format!("appearance-mode-{val}")))
                    .accessibility_label(label)
                    .flex()
                    .flex_col()
                    .items_stretch()
                    .gap(px(8.))
                    .p(px(8.))
                    .rounded(px(18.))
                    .when_else(selected, |card| card.border_2(), |card| card.border_1())
                    .border_color(if selected {
                        rgb(p.primary.rgb()).into()
                    } else {
                        surface_border(&p)
                    })
                    .bg(if selected {
                        rgba_alpha(p.primary, 0.10)
                    } else {
                        rgba_alpha(p.card, 0.6)
                    })
                    .cursor_pointer()
                    .hover(move |card| {
                        card.bg(rgba_alpha(p.foreground, if selected { 0.09 } else { 0.05 }))
                    })
                    .child(mode_preview(val, swatches, &p))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .w_full()
                            .px(px(4.))
                            .pb(px(2.))
                            .child(
                                div()
                                    .text_role(TextRole::Secondary)
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(label),
                            )
                            .when(selected, |row| {
                                row.child(div().text_color(rgb(p.primary.rgb())).child(
                                    icon_weighted(I::CheckCircle, 16., PhosphorWeight::Fill),
                                ))
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let next_theme = value_owned.clone();
                        if this.change(
                            SettingsChange::Theme,
                            move |s| {
                                s.theme = next_theme;
                            },
                            cx,
                        ) {
                            this.stop_theme_preview(cx);
                        }
                    }))
            }),
        );

        let mode_section = settings_group(
            section_heading().child(row_copy(
                ui_text!("settings.appearance.customization.colors"),
                None,
                &p,
            )),
            group_surface(&p).child(mode_cards),
        );

        let theme_label = ui_text!("settings.appearance.customization.theme");
        let theme_card = group_surface(&p).child(
            row_button(
                "open-theme-page",
                Hsla::transparent_black(),
                rgb(p.foreground.rgb()).into(),
                &p,
                window,
                cx,
            )
            .accessibility_label(theme_label)
            .w_full()
            .min_h(px(64.))
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .py(px(12.))
            .rounded(px(SETTINGS_CARD_RADIUS))
            .cursor_pointer()
            .child(row_copy(theme_label, Some(&active_label), &p))
            .child(
                div()
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(icon(I::CaretRight, 16.)),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_theme_page(window, cx);
            })),
        );

        // 3. Background image section
        let bg_enabled = background_enabled(settings);
        let bg_path = background_path(settings);
        let bg_mode = background_mode(settings);
        let bg_mode_value = match bg_mode {
            background_image::BackgroundImageMode::Cover => "cover",
            background_image::BackgroundImageMode::Contain => "contain",
            background_image::BackgroundImageMode::Repeat => "repeat",
        };

        let bg_section = group_surface(&p)
            .child(
                group_row(&p, false)
                    .child(row_copy(
                        ui_text!("settings.appearance.background_image"),
                        Some(ui_text!("settings.appearance.customization.background_image_display")),
                        &p,
                    ))
                    .child(
                        mumo_switch("bg-image-toggle", bg_enabled, &p, scheme)
                            .accessibility_label(ui_text!("settings.appearance.customization.background_image"))
                            .on_toggle(cx.listener(|this, &next, _, cx| {
                                this.set_extra(
                                    SettingsChange::Theme,
                                    "backgroundImageEnabled",
                                    next,
                                    cx,
                                );
                            })),
                    ),
            )
            .child(reveal(
                "bg-image-details",
                bg_enabled,
                div()
                    .flex()
                    .flex_col()
                    .child(
                        group_row(&p, true)
                            .child(row_copy(ui_text!("settings.appearance.pick_background_image.image_file"), None, &p))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .w(px(280.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .rounded_full()
                                            .border_1()
                                            .border_color(rgb(p.input.rgb()))
                                            .bg(rgb(p.muted.rgb()))
                                            .px(px(12.))
                                            .py(px(7.))
                                            .text_role(TextRole::Secondary)
                                            .truncate()
                                            .child(SharedString::from(if bg_path.is_empty() {
                                                ui_text!("settings.appearance.background_image.unset").to_owned()
                                            } else {
                                                bg_path
                                            })),
                                    )
                                    .child(with_tooltip(
                                        mumo_button(
                                            "bg-pick-file",
                                            ButtonVariant::Outline,
                                            ButtonSize::IconSm,
                                            &p,
                                        )
                                        .accessibility_label(ui_text!("settings.appearance.customization.background_image_select"))
                                        .child(icon(I::FolderOpen, 16.))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.pick_background_image(cx);
                                            }),
                                        ),
                                        "bg-pick-tip",
                                        ui_text!("settings.appearance.customization.background_image_select"),
                                        &p,
                                    )),
                            ),
                    )
                    .child(
                        group_row(&p, true)
                            .child(row_copy(
                                ui_text!("settings.appearance.background_opacity.label"),
                                Some(ui_text!("settings.appearance.customization.background_image_region")),
                                &p,
                            ))
                            .child(
                                div()
                                    .w(px(96.))
                                    .child(input_shell(&p, Input::new(&st.opacity_input))),
                            ),
                    )
                    .child(
                        group_row(&p, true)
                            .child(row_copy(
                                ui_text!("settings.appearance.customization.display_method"),
                                Some(ui_text!("settings.appearance.customization.image_display_method_select")),
                                &p,
                            ))
                            .child(
                                mumo_select(
                                    "bg-image-mode",
                                    vec![
                                        SelectOption::new("cover", ui_text!("settings.appearance.background_fit.cover")),
                                        SelectOption::new("contain", ui_text!("settings.appearance.background_fit.contain")),
                                        SelectOption::new("repeat", ui_text!("settings.appearance.background_fit.tile")),
                                    ],
                                    bg_mode_value,
                                    &p,
                                    scheme,
                                )
                                .size(SelectSize::Sm)
                                .min_w(160.)
                                .anchor(Anchor::TopRight)
                                .accessibility_label(ui_text!("settings.appearance.customization.background_image_display_method"))
                                .on_change(cx.listener(
                                    |this, value: &String, _, cx| {
                                        this.set_extra(
                                            SettingsChange::Theme,
                                            "backgroundImageMode",
                                            value.as_str(),
                                            cx,
                                        );
                                    },
                                )),
                            ),
                    ),
            ).scroll_to_bottom_on_open(&self.scroll));

        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(mode_section)
            .child(theme_card)
            .child(bg_section)
            .into_any_element()
    }

    pub(super) fn open_theme_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = &mut self.appearance {
            state.theme_page_open = true;
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn theme_page(&mut self, settings: &SettingsFile, cx: &mut Context<Self>) -> AnyElement {
        let state = self.appearance.as_ref().expect("appearance state");
        if state.editor.is_some() {
            return self.theme_editor_subpage(cx);
        }
        let p = self.palette;
        let active = active_theme(settings, self.scheme);
        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(back_button(
                "theme-page-back",
                false,
                &p,
                cx.listener(|this, _, window, cx| this.back(window, cx)),
            ))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ui_text!("settings.appearance.customization.theme")),
            )
            .into_any_element();
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(12.))
            .px(px(24.))
            .pt(px(12.))
            .pb(px(16.))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().truncate().child(ui_fmt!(
                        "settings.appearance.active_theme",
                        name = active.name,
                    )))
                    .child(self.theme_import_picker(cx)),
            )
            .child(self.theme_cards(settings, &active.id, cx));
        settings_subpage_frame("theme-subpage", header, body, None)
    }
}
