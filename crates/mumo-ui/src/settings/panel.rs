use super::{BackSettingsLayer, SettingsSection, SettingsView, parts};
use crate::components::SmoothScrollExt;
use crate::typography::{TextRole, TextRoleExt};
use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, DialogSize, button::row_button, dialog::SETTINGS_CORNER_RADIUS, mumo_dialog,
        mumo_icon_button, mumo_toast, with_tooltip,
    },
    motion::{EASE, EASE_SETTLE, entrance, rgba_alpha},
};
use gpui_kit::{
    Context, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window,
    base::{FocusTrapElement, Scrollbar},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use std::time::{Duration, Instant};

impl SettingsView {
    pub(super) fn field_toast(&self, cx: &Context<Self>) -> crate::components::MumoToast {
        let message = self.toast.clone().filter(|_| self.validation.is_active());
        mumo_toast("settings-field-toast", message, &self.palette)
            .in_flow()
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.toast = None;
                cx.notify();
            }))
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_locale_inputs(window, cx);
        let p = self.palette;
        let scheme = self.scheme;
        let settings = self.store.snapshot();
        let narrow = window.viewport_size().width < px(768.);
        let detail = !narrow || self.narrow_detail;
        let appearance = self.appearance.as_ref();
        let theme_page = self.active == SettingsSection::Appearance
            && appearance.is_some_and(|state| state.theme_page_open);
        let subpage_open = detail
            && (self.form.is_some()
                || self.style_editor.is_some()
                || self.local_models_open
                || self.providers.choosing_preset
                || self.providers.editor.is_some()
                || (self.active == SettingsSection::Speech
                    && self
                        .speech_state
                        .as_ref()
                        .is_some_and(|st| st.editor.is_some()))
                || theme_page);

        let nested_provider = subpage_open
            && self.providers.choosing_preset
            && (self.providers.editor.is_some() || self.local_models_open);
        let nested_theme =
            subpage_open && theme_page && appearance.is_some_and(|state| state.editor.is_some());
        let nested_local = subpage_open
            && self.local_models_open
            && self.local_models.as_ref().is_some_and(|state| {
                state.page != crate::components::local_models::LocalPage::Library
            });
        let depth = u8::from(narrow && detail)
            + u8::from(subpage_open)
            + u8::from(nested_provider || nested_theme)
            + u8::from(nested_local);
        let layer = (self.active, depth);
        let now = Instant::now();
        if self.opened && self.layer != Some(layer) {
            self.layer_started_at = self.layer.map(|_| now);
            self.layer = Some(layer);
        }
        let drill = narrow || subpage_open;
        let page_progress = entrance(
            self.layer_started_at,
            now,
            Duration::ZERO,
            Duration::from_millis(if drill { 200 } else { 150 }),
            if drill { EASE_SETTLE } else { EASE },
            window,
            cx,
        );
        let sidebar_bg = rgba_alpha(p.background, 0.75);
        let editor_busy = self.editor_busy();

        let nav =
            self.settings_search_results(window, cx).unwrap_or_else(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(if narrow { 4. } else { 2. }))
                    .px(px(12.))
                    .pb(px(12.))
                    .when(narrow, |d| d.w_full().pt(px(12.)))
                    .when(!narrow, |d| d.w(px(224.)))
                    .children(SettingsSection::ALL.into_iter().enumerate().map(
                        |(index, section)| {
                            let active = section == self.active && !narrow;
                            row_button(
                                ("settings-section", index),
                                if active {
                                    rgb(p.accent.rgb()).into()
                                } else {
                                    Hsla::transparent_black()
                                },
                                if active {
                                    rgb(p.accent_foreground.rgb()).into()
                                } else if narrow {
                                    rgb(p.foreground.rgb()).into()
                                } else {
                                    rgb(p.muted_foreground.rgb()).into()
                                },
                                &p,
                                window,
                                cx,
                            )
                            .disabled(editor_busy)
                            .accessibility_label(section.label())
                            .flex()
                            .h(px(36.))
                            .w_full()
                            .items_center()
                            .gap(px(10.))
                            .px(px(12.))
                            .rounded_full()
                            .text_role(TextRole::Secondary)
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .selected(active)
                            .when(active, |row| {
                                row.bg(rgb(p.accent.rgb()))
                                    .text_color(rgb(p.accent_foreground.rgb()))
                            })
                            .when_else(
                                narrow,
                                |row| {
                                    row.h(px(56.))
                                        .gap(px(14.))
                                        .rounded(px(18.))
                                        .text_role(TextRole::InteractiveItem)
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .size(px(40.))
                                                .flex_shrink_0()
                                                .rounded_full()
                                                .bg(rgba_alpha(p.muted, 0.7))
                                                .child(icon(section.icon(), 20.)),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.))
                                                .flex_1()
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .child(section.label()),
                                                )
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_role(TextRole::Helper)
                                                        .text_color(rgb(p.muted_foreground.rgb()))
                                                        .child(section.subtitle()),
                                                ),
                                        )
                                },
                                |row| {
                                    row.child(icon(section.icon(), 16.))
                                        .child(div().flex_1().truncate().child(section.label()))
                                },
                            )
                            .when(
                                section == SettingsSection::About && self.about_update.is_some(),
                                |row| {
                                    row.child(
                                        div()
                                            .text_color(rgb(p.primary.rgb()))
                                            .child(icon(I::ArrowCircleDown, 15.)),
                                    )
                                },
                            )
                            .when(narrow, |row| {
                                row.child(
                                    div()
                                        .text_color(rgb(p.muted_foreground.rgb()))
                                        .child(icon(I::CaretRight, 16.)),
                                )
                            })
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.navigate(section, true, window, cx);
                                },
                            ))
                        },
                    ))
                    .into_any_element()
            });

        let nav_pane = div()
            .flex()
            .flex_col()
            .h_full()
            .when(narrow, |d| d.flex_1().min_w_0())
            .when(!narrow, |d| {
                d.w(px(224.))
                    .flex_shrink_0()
                    // GPUI clips overflow to a rectangle, so the sidebar needs its own inset corners.
                    .rounded_l(px(SETTINGS_CORNER_RADIUS - 1.))
                    .border_r_1()
                    .border_color(rgba_alpha(p.border, 0.6))
                    .bg(sidebar_bg)
            })
            .child(if narrow {
                div()
                    .h(px(56.))
                    .px(px(24.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_role(TextRole::SmallHeading)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(ui_text!("common.settings")),
                    )
                    .child(with_tooltip(
                        mumo_icon_button(
                            "settings-close-nav",
                            I::X,
                            ui_text!("common.close"),
                            ButtonSize::Icon,
                            &p,
                        )
                        .mr(px(-9.))
                        .disabled(editor_busy)
                        .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                        "settings-close-nav-tip",
                        ui_text!("common.close"),
                        &p,
                    ))
            } else {
                div()
                    .h(px(64.))
                    .px(px(24.))
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_role(TextRole::PageHeading)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(ui_text!("common.settings")),
                    )
            })
            .children(self.settings_search_field(window, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("settings-navigation")
                            .h_full()
                            .overflow_y_scroll()
                            .smooth_scroll(&self.nav_scroll)
                            .child(nav),
                    )
                    .child(Scrollbar::vertical(&self.nav_scroll)),
            )
            .when(narrow, |nav| {
                nav.relative()
                    .top(px(4.0 * (1.0 - page_progress)))
                    .opacity(page_progress)
            });

        let page_content = if detail {
            self.settings_page(&settings, window, cx)
        } else {
            div().into_any_element()
        };

        let close_btn = with_tooltip(
            mumo_icon_button(
                "settings-close",
                I::X,
                ui_text!("common.close"),
                ButtonSize::Icon,
                &p,
            )
            .mr(px(-9.))
            .disabled(editor_busy)
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            "settings-close-tip",
            ui_text!("common.close"),
            &p,
        );

        let mut right_pane = div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .flex_col();

        if subpage_open {
            right_pane = right_pane
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .top(px(4.0 * (1.0 - page_progress)))
                        .opacity(page_progress)
                        .child(page_content),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(12.))
                        .right(px(16.))
                        .child(close_btn),
                );
        } else {
            let search = self.scroll.clone();
            right_pane = right_pane
                .child(
                    div()
                        .h(px(if narrow { 56. } else { 64. }))
                        .px(px(24.))
                        .flex()
                        .items_center()
                        .gap(px(if narrow { 8. } else { 12. }))
                        .flex_shrink_0()
                        .when(narrow && self.narrow_detail, |header| {
                            header.child(parts::back_button(
                                "settings-back-narrow",
                                false,
                                &p,
                                cx.listener(|this, _, window, cx| this.back(window, cx)),
                            ))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_role(TextRole::SmallHeading)
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(self.active.label()),
                        )
                        .child(close_btn),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(
                            div()
                                .id("settings-body")
                                .h_full()
                                .overflow_y_scroll()
                                .smooth_scroll(&search)
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(20.))
                                        .px(px(24.))
                                        .py(px(24.))
                                        .when(!narrow, |page| page.opacity(page_progress))
                                        .child(page_content),
                                ),
                        )
                        .child(Scrollbar::vertical(&search)),
                );
        }

        if narrow && !subpage_open {
            right_pane = right_pane
                .top(px(4.0 * (1.0 - page_progress)))
                .opacity(page_progress);
        }

        let confirmation = if self.opened && detail {
            self.records_confirmation(cx).or_else(|| match self.active {
                SettingsSection::Providers if self.local_models_open => {
                    self.local_model_confirmation(cx)
                }
                SettingsSection::Providers => self.provider_confirmation(cx),
                SettingsSection::Speech => self.speech_confirmation(cx),
                SettingsSection::Snapshot => self.snapshot_dialog(cx),
                SettingsSection::Appearance => self
                    .theme_refresh_dialog(cx)
                    .or_else(|| self.theme_import_overlay(window, cx))
                    .or_else(|| self.theme_confirmation(cx)),
                _ => None,
            })
        } else {
            None
        };

        let confirmation_open = confirmation.is_some();
        if confirmation_open != self.confirmation_open {
            let target = if confirmation_open {
                Some(
                    self.theme_marketplace_focus(cx)
                        .unwrap_or_else(|| self.confirmation_focus.clone()),
                )
            } else if self.opened && self.confirmation_focus.contains_focused(window, cx) {
                Some(self.focus.clone())
            } else {
                None
            };
            self.confirmation_open = confirmation_open;
            if let Some(target) = target {
                window.defer(cx, move |window, cx| target.focus(window, cx));
            }
        }
        let confirmation = confirmation.map(|overlay| {
            div()
                .id("settings-confirmation")
                .absolute()
                .inset_0()
                .track_focus(&self.confirmation_focus)
                .child(overlay)
                .focus_trap("settings-confirmation-focus", &self.confirmation_focus)
        });

        let toast = |id| {
            mumo_toast(id, self.toast.clone(), &p).on_dismiss(cx.listener(|this, _, _, cx| {
                this.toast = None;
                cx.notify();
            }))
        };
        let pages = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .w_full()
            .h_full()
            .text_color(rgb(p.foreground.rgb()))
            .text_role(TextRole::UiBody)
            .when(!narrow || !detail, |panel| panel.child(nav_pane))
            .when(detail, |panel| panel.child(right_pane))
            .when(
                !confirmation_open && !self.validation.is_active(),
                |panel| {
                    panel.child(
                        div()
                            .absolute()
                            .inset_0()
                            .when(!narrow, |slot| slot.left(px(224.)))
                            .child(toast("settings-toast")),
                    )
                },
            );
        let inner = div()
            .id("mumo-settings")
            .when(
                confirmation_open,
                crate::components::dialog::hide_modal_background,
            )
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .size_full()
            .children(self.theme_preview_banner(cx))
            .child(pages)
            .focus_trap("mumo-settings-focus", &self.focus);

        let modal = mumo_dialog(
            "mumo-settings-modal",
            self.opened,
            DialogSize::Settings,
            &p,
            scheme,
            inner,
        )
        .on_dismiss(cx.listener(|this, _, window, cx| this.back(window, cx)));

        div()
            .id("settings-overlays")
            .absolute()
            .inset_0()
            .key_context("MumoSettings")
            .on_action(cx.listener(|this, _: &BackSettingsLayer, window, cx| {
                this.back(window, cx);
            }))
            .child(modal)
            .children(confirmation)
            .when(confirmation_open, |root| {
                root.child(toast("settings-confirmation-toast"))
            })
    }
}
