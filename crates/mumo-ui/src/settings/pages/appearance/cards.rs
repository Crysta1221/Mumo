use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};
use gpui_kit::{
    Div, StatefulInteractiveElement,
    base::{Button, Scrollbar},
};

use super::*;
use crate::components::{MumoPopover, SmoothScrollExt, mumo_icon_button};
use crate::settings::parts::empty_note;

#[derive(Clone, Copy)]
enum ThemeAction {
    Preview,
    Duplicate,
    Edit,
    Delete,
}

fn scheme_label(scheme: ColorScheme) -> &'static str {
    match scheme {
        ColorScheme::Light => ui_text!("settings.appearance.light"),
        ColorScheme::Dark => ui_text!("settings.appearance.dark"),
    }
}

pub(super) fn native_side(theme: &Theme) -> Option<ColorScheme> {
    match (theme.light.is_empty(), theme.dark.is_empty()) {
        (false, true) => Some(ColorScheme::Light),
        (true, false) => Some(ColorScheme::Dark),
        _ => None,
    }
}

fn swatch(theme: &Theme, scheme: ColorScheme) -> Div {
    let p = theme.palette(scheme);
    div()
        .size(px(26.))
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .border_color(rgb(p.primary.rgb()))
        .bg(linear_gradient(
            140.,
            linear_color_stop(rgb(mix_color_oklch(p.card, p.primary, 0.65).rgb()), 0.),
            linear_color_stop(rgb(p.background.rgb()), 1.),
        ))
}

fn pack_title<'a>(settings: &'a SettingsFile, id: &str, variants: &[&'a Theme]) -> &'a str {
    if let Some(title) = settings
        .extra
        .get(MARKETPLACE_OPTIONS)
        .and_then(|options| options[id]["name"].as_str())
    {
        return title;
    }
    let author = variants[0].author.as_str();
    if !author.is_empty()
        && variants.iter().all(|theme| {
            theme
                .name
                .get(..author.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(author))
                && theme
                    .name
                    .get(author.len()..)
                    .is_some_and(|rest| rest.starts_with(' '))
        })
    {
        author
    } else {
        variants[0].name.as_str()
    }
}

impl SettingsView {
    pub(super) fn theme_cards(
        &self,
        settings: &SettingsFile,
        active_id: &str,
        cx: &Context<Self>,
    ) -> Div {
        let p = &self.palette;
        let state = self.appearance.as_ref().expect("appearance state");
        let query = state.theme_filter.read(cx).value().trim().to_lowercase();
        let matches = |value: &str| value.to_lowercase().contains(&query);
        let themes = all_themes(settings);
        let mut list = div().flex().flex_col().gap(px(14.)).pr(px(12.));
        let mut visible = false;
        for category in ThemeCategory::ALL {
            let themes: Vec<_> = themes
                .iter()
                .filter(|theme| ThemeCategory::for_id(&theme.id) == category)
                .collect();
            let rows: Vec<_> = if category == ThemeCategory::Marketplace {
                let mut packs: Vec<(&str, Vec<&Theme>)> = Vec::new();
                for theme in themes {
                    let Some(pack) = marketplace_pack_id(&theme.id) else {
                        continue;
                    };
                    if let Some((_, variants)) = packs.iter_mut().find(|(id, _)| *id == pack) {
                        variants.push(theme);
                    } else {
                        packs.push((pack, vec![theme]));
                    }
                }
                packs
                    .into_iter()
                    .flat_map(|(id, variants)| {
                        let pack_matches = matches(pack_title(settings, id, &variants));
                        variants
                            .into_iter()
                            .filter(move |theme| pack_matches || matches(&theme.name))
                    })
                    .collect()
            } else {
                themes
                    .into_iter()
                    .filter(|theme| matches(&theme.name))
                    .collect()
            };
            let empty = rows.is_empty();
            if empty && !query.is_empty() {
                continue;
            }
            visible = true;
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_role(TextRole::Label)
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(category.label()),
                    )
                    .when(!empty, |section| {
                        section.child(crate::settings::parts::group_surface(p).children(
                            rows.into_iter().enumerate().map(|(index, theme)| {
                                self.theme_row(theme, theme.id == active_id, index > 0, cx)
                            }),
                        ))
                    })
                    .when(empty, |section| {
                        section.child(
                            div()
                                .py(px(4.))
                                .text_role(TextRole::Helper)
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(ui_text!("settings.appearance.category.empty")),
                        )
                    }),
            );
        }
        if !visible {
            list = list.child(empty_note(
                ui_text!("settings.appearance.category.no_matches"),
                p,
            ));
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(12.))
            .child(
                input_shell(
                    p,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(icon(I::MagnifyingGlass, 15.)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&state.theme_filter)),
                        ),
                )
                .flex_shrink_0()
                .border_color(surface_border(p)),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("theme-list-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .smooth_scroll(&state.theme_scroll)
                            .child(list),
                    )
                    .child(Scrollbar::vertical(&state.theme_scroll)),
            )
    }

    fn theme_row(&self, theme: &Theme, active: bool, divider: bool, cx: &Context<Self>) -> Div {
        let p = &self.palette;
        let native = native_side(theme);
        let side = native.unwrap_or(self.scheme);
        let selection = Button::new(SharedString::from(format!("pick-theme-{}", theme.id)))
            .accessibility_label(theme.name.clone())
            .selected(active)
            .flex()
            .items_center()
            .justify_start()
            .gap(px(9.))
            .min_w_0()
            .flex_1()
            .px(px(6.))
            .py(px(5.))
            .rounded(px(8.))
            .when(!active, |button| {
                button.hover({
                    let hover = rgba_alpha(p.foreground, p.hover_alpha);
                    move |row| row.bg(hover)
                })
            })
            .child(swatch(theme, side))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(theme.name.clone()),
                    )
                    .children(native.map(|side| {
                        div()
                            .text_role(TextRole::Caption)
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(scheme_label(side))
                    })),
            )
            .when(active, |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(p.primary.rgb()))
                        .child(icon_weighted(I::CheckCircle, 15., PhosphorWeight::Fill)),
                )
            })
            .on_click(cx.listener({
                let id = theme.id.clone();
                move |this, _, window, cx| this.select_theme(&id, native, window, cx)
            }));
        let view = cx.weak_entity();
        let palette = *p;
        let is_preset = preset(&theme.id).is_some();
        let rows = if is_preset { 2. } else { 4. };
        let padding = px(4.);
        let height =
            px(crate::components::button::DEFAULT_BUTTON_HEIGHT * rows) + (padding + px(1.)) * 2.;
        let actions = MumoPopover::new(SharedString::from(format!("theme-menu-{}", theme.id)))
            .anchor(Anchor::TopRight)
            .fit_height(height)
            .offset(px(4.))
            .trigger(mumo_icon_button(
                SharedString::from(format!("theme-actions-{}", theme.id)),
                I::DotsThree,
                ui_fmt!("settings.appearance.actions", name = theme.name),
                ButtonSize::IconSm,
                p,
            ))
            .content({
                let theme = theme.clone();
                move |_, _, cx| {
                    use ThemeAction::*;
                    let mut menu = div()
                        .flex()
                        .flex_col()
                        .w(px(172.))
                        .p(padding)
                        .rounded(px(18.))
                        .border_1()
                        .border_color(surface_border(&palette))
                        .bg(rgb(palette.popover.rgb()))
                        .text_color(rgb(palette.popover_foreground.rgb()))
                        .shadow_lg();
                    for (action, id, glyph, label) in [
                        (
                            Preview,
                            "preview",
                            I::Eye,
                            ui_text!("settings.appearance.preview"),
                        ),
                        (
                            Duplicate,
                            "duplicate",
                            I::Copy,
                            ui_text!("settings.appearance.duplicate"),
                        ),
                        (Edit, "edit", I::PencilSimple, ui_text!("common.edit")),
                        (Delete, "delete", I::Trash, ui_text!("common.delete")),
                    ] {
                        if matches!(action, Edit | Delete) && is_preset {
                            continue;
                        }
                        let popover = cx.weak_entity();
                        let view = view.clone();
                        let theme = theme.clone();
                        menu = menu.child(
                            mumo_button(id, ButtonVariant::Ghost, ButtonSize::Default, &palette)
                                .w_full()
                                .justify_start()
                                .gap(px(10.))
                                .when(matches!(action, Delete), |button| {
                                    button.text_color(rgb(palette.destructive.rgb()))
                                })
                                .child(icon(glyph, 16.))
                                .text_label(label)
                                .on_click(move |_, window, cx| {
                                    let _ = popover
                                        .update(cx, |popover, cx| popover.dismiss(window, cx));
                                    let _ = view.update(cx, |this, cx| match action {
                                        Preview => this.preview_theme(theme.clone(), window, cx),
                                        Duplicate => this.duplicate_theme(&theme, cx),
                                        Edit => this.open_theme_editor(
                                            Some(theme.id.clone()),
                                            ui_fmt!(
                                                "settings.appearance.customization.edit",
                                                edit_name = theme.name
                                            ),
                                            ui_text!("common.save"),
                                            theme.clone(),
                                            window,
                                            cx,
                                        ),
                                        Delete => {
                                            if let Some(state) = &mut this.appearance {
                                                state.deleting_theme =
                                                    Some((theme.id.clone(), theme.name.clone()));
                                                cx.notify();
                                            }
                                        }
                                    });
                                }),
                        );
                    }
                    menu
                }
            });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .px(px(10.))
            .py(px(5.))
            .when(divider, |row| {
                row.border_t_1().border_color(surface_border(p))
            })
            .child(selection)
            .child(actions)
    }

    fn select_theme(
        &mut self,
        id: &str,
        native: Option<ColorScheme>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.change(
            SettingsChange::Theme,
            |settings| choose_theme(settings, id, native, window.appearance()),
            cx,
        ) {
            self.stop_theme_preview(cx);
        }
    }

    fn duplicate_theme(&mut self, theme: &Theme, cx: &mut Context<Self>) {
        let copy_name = ui_fmt!("settings.appearance.duplicate_name", name = theme.name);
        let mut copy = theme.clone();
        let colors = |side| {
            let p = theme.palette(side);
            ThemeToken::ALL
                .iter()
                .map(|&token| (token, p.get(token)))
                .collect()
        };
        copy.light = colors(ColorScheme::Light);
        copy.dark = colors(ColorScheme::Dark);
        copy.light_overrides.clear();
        copy.dark_overrides.clear();
        copy.id = format!("custom-{}", Uuid::new_v4());
        copy.source = Some(ThemeSource::Mumo);
        if self.change(
            SettingsChange::Theme,
            |settings| {
                let mut themes = custom_themes(settings);
                let mut name = copy_name.clone();
                let mut suffix = 2;
                while themes
                    .iter()
                    .any(|item| item.name.eq_ignore_ascii_case(&name))
                {
                    name = format!("{copy_name} ({suffix})");
                    suffix += 1;
                }
                copy.name = name;
                themes.push(copy);
                settings.extra.insert("customThemes".into(), json!(themes));
            },
            cx,
        ) {
            self.status(ui_text!("settings.appearance.duplicated"), cx);
        }
    }
}
