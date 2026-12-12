use crate::components::SmoothScrollExt;
use crate::preferences;
use std::rc::Rc;

use super::super::{Workspace, mode_value};
use super::Dialog;
use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon, icon_weighted},
    components::{SelectOption, SelectSize, mumo_segmented, mumo_select, mumo_switch},
    composer::mode_label,
    motion::{hover_bg, rgba_alpha},
    turn_config,
};
use gpui_kit::{
    Anchor, AnyElement, App, Axis, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
    base::{Radio, RadioGroup, Scrollbar},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{storage::Mode, theme::ThemePalette};
use serde_json::json;

impl Dialog {
    pub(super) fn mode_content(
        &self,
        workspace: &Workspace,
        max_height: gpui_kit::Pixels,
        cx: &Context<Workspace>,
    ) -> AnyElement {
        let palette = &workspace.palette;
        let scheme = workspace.scheme;
        let mode = workspace.mode;
        let common = workspace.settings.extra.get("common");
        let values = workspace.settings.extra.get(mode.id());
        let active = workspace.active_model(mode);
        let translation_only =
            mode == Mode::Translate && active.is_some_and(|m| m.target.translation_only);
        let supports_glossary =
            active.is_some_and(|m| matches!(m.local_profile.as_deref(), Some("hunyuan" | "index")));
        let has_notes_fallback = workspace.models.iter().any(|m| m.usable_in(Mode::Talk));
        let glossary_disabled = translation_only && !supports_glossary;
        let notes_disabled = translation_only && !has_notes_fallback;
        let detail_disabled = translation_only && !has_notes_fallback;

        let approach = turn_config::string(common, "approach", preferences::NATURAL);
        let detail_opts = [
            preferences::CONCISE,
            preferences::STANDARD,
            preferences::DETAILED,
        ];
        let detail = turn_config::string(common, "detail", preferences::STANDARD);
        let detail_idx = detail_opts.iter().position(|o| *o == detail).unwrap_or(1);
        let glossary = turn_config::bool_setting(common, "glossary", true);
        let auto_mode = turn_config::bool_setting(common, "autoMode", true);
        let enter_to_send = workspace.settings.enter_to_send;

        let fields: &[(&str, &str, &[&str])] = match mode {
            Mode::Translate => &[
                (
                    "notes",
                    ui_text!("mode_settings.mode_content.label"),
                    &[preferences::ENABLED, preferences::DISABLED],
                ),
                (
                    "preserveTokens",
                    ui_text!("mode_settings.mode_content.label_2"),
                    &[preferences::ENABLED, preferences::DISABLED],
                ),
                (
                    "autoVerifyBack",
                    ui_text!("mode_settings.mode_content.back_translation"),
                    &[preferences::DISABLED, preferences::ENABLED],
                ),
            ],
            Mode::Talk => &[
                (
                    "examples",
                    ui_text!("mode_settings.mode_content.example"),
                    &[preferences::ENABLED, preferences::DISABLED],
                ),
                (
                    "variants",
                    ui_text!("mode_settings.mode_content.label_3"),
                    &[preferences::STANDARD, preferences::MULTIPLE],
                ),
            ],
            Mode::Learn => &[
                (
                    "kind",
                    ui_text!("mode_settings.kind"),
                    &[
                        preferences::CORRECTION,
                        preferences::EXPLAIN,
                        preferences::DRILL,
                    ],
                ),
                (
                    "level",
                    ui_text!("mode_settings.level"),
                    &[
                        preferences::BEGINNER,
                        preferences::INTERMEDIATE,
                        preferences::ADVANCED,
                    ],
                ),
                (
                    "suggestion",
                    ui_text!("mode_settings.mode_content.label_4"),
                    &[preferences::ENABLED, preferences::DISABLED],
                ),
                (
                    "readingAid",
                    ui_text!("mode_settings.mode_content.pronunciation"),
                    &[preferences::DISABLED, preferences::ENABLED],
                ),
            ],
        };

        let scroll = self.mode_scroll.clone();
        let hover = hover_bg(palette);

        let approach_cards = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .when(translation_only, |el| el.opacity(0.5))
                    .child(ui_text!("mode_settings.mode_content.label_5")),
            )
            .child(
                RadioGroup::new("mode-approach")
                    .axis(Axis::Horizontal)
                    .flex()
                    .gap(px(10.))
                    .children(
                        [
                            (
                                preferences::NATURAL,
                                I::Feather,
                                ui_text!("mode_settings.mode_content.label_6"),
                            ),
                            (
                                preferences::LITERAL,
                                I::Scales,
                                ui_text!("mode_settings.mode_content.source"),
                            ),
                        ]
                        .into_iter()
                        .map(|(val, glyph, desc)| {
                            let selected = approach == val;
                            let border: Hsla = if selected {
                                rgb(palette.primary.rgb()).into()
                            } else {
                                rgb(palette.border.rgb()).into()
                            };
                            let bg: Hsla = if selected {
                                rgba_alpha(palette.primary, 0.10)
                            } else {
                                rgba_alpha(palette.popover, 0.0)
                            };
                            Radio::new(SharedString::from(format!("approach-card-{val}")))
                                .checked(selected)
                                .disabled(translation_only)
                                .accessibility_label(preferences::label(val))
                                .flex()
                                .flex_col()
                                .flex_1()
                                .gap(px(6.))
                                .p(px(12.))
                                .rounded(px(16.))
                                .border_1()
                                .border_color(border)
                                .bg(bg)
                                .focus_visible({
                                    let ring = rgb(palette.ring.rgb());
                                    move |style| style.border_color(ring)
                                })
                                .when(translation_only, |card| card.opacity(0.5))
                                .when(!translation_only, |card| {
                                    card.cursor_pointer().when(!selected, |card| {
                                        card.hover(move |style| style.bg(hover))
                                    })
                                })
                                .on_change({
                                    let view = cx.entity().downgrade();
                                    move |_, _, window, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.patch_settings(|settings| {
                                                let entry = settings
                                                    .extra
                                                    .entry("common".into())
                                                    .or_insert_with(|| json!({}));
                                                if !entry.is_object() {
                                                    *entry = json!({});
                                                }
                                                entry["approach"] = json!(val);
                                            });
                                            this.refresh_composer(window, cx);
                                        });
                                    }
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .text_color(rgb(if selected {
                                                    palette.primary.rgb()
                                                } else {
                                                    palette.muted_foreground.rgb()
                                                }))
                                                .child(icon(glyph, 16.)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .text_size(px(14.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(preferences::label(val)),
                                        )
                                        .when(selected, |row| {
                                            row.child(
                                                div().text_color(rgb(palette.primary.rgb())).child(
                                                    icon_weighted(
                                                        I::CheckCircle,
                                                        16.,
                                                        PhosphorWeight::Fill,
                                                    ),
                                                ),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .line_height(px(17.))
                                        .text_color(rgb(palette.muted_foreground.rgb()))
                                        .child(desc),
                                )
                        }),
                    ),
            );

        let common_section = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .py(px(16.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(palette.muted_foreground.rgb()))
                    .child(ui_text!("mode_settings.mode_content.settings")),
            )
            .child(approach_cards)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .pt(px(4.))
                    .when(detail_disabled, |el| el.opacity(0.5))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(ui_text!("mode_settings.mode_content.detail")),
                    )
                    .child(
                        mumo_select(
                            "mode-common-detail",
                            detail_opts
                                .map(|value| SelectOption::new(value, preferences::label(value)))
                                .into(),
                            detail_opts[detail_idx],
                            palette,
                            scheme,
                        )
                        .size(SelectSize::Sm)
                        .min_w(112.)
                        .anchor(Anchor::TopRight)
                        .accessibility_label(ui_text!("mode_settings.mode_content.detail"))
                        .disabled(detail_disabled)
                        .on_change(cx.listener(
                            move |this, next: &String, window, cx| {
                                this.patch_settings(|settings| {
                                    let entry = settings
                                        .extra
                                        .entry("common".into())
                                        .or_insert_with(|| json!({}));
                                    if !entry.is_object() {
                                        *entry = json!({});
                                    }
                                    entry["detail"] = json!(next);
                                });
                                this.refresh_composer(window, cx);
                            },
                        )),
                    ),
            )
            .child(
                switch_row(
                    "mode-common-glossary",
                    ui_text!("mode_settings.mode_content.term"),
                    Some(ui_text!("mode_settings.mode_content.output")),
                    glossary,
                    glossary_disabled,
                    palette,
                    scheme,
                    cx.listener(|this, &next, window, cx| {
                        this.patch_settings(|settings| {
                            let entry = settings
                                .extra
                                .entry("common".into())
                                .or_insert_with(|| json!({}));
                            if !entry.is_object() {
                                *entry = json!({});
                            }
                            entry["glossary"] = json!(next);
                        });
                        this.refresh_composer(window, cx);
                    }),
                )
                .pt(px(4.)),
            )
            .child(
                switch_row(
                    "mode-common-automode",
                    ui_text!("mode_settings.mode_content.label_7"),
                    Some(ui_text!(
                        "mode_settings.mode_content.support_input_translation"
                    )),
                    auto_mode,
                    translation_only,
                    palette,
                    scheme,
                    cx.listener(|this, &next, window, cx| {
                        this.patch_settings(|settings| {
                            let entry = settings
                                .extra
                                .entry("common".into())
                                .or_insert_with(|| json!({}));
                            if !entry.is_object() {
                                *entry = json!({});
                            }
                            entry["autoMode"] = json!(next);
                        });
                        this.refresh_composer(window, cx);
                    }),
                )
                .pt(px(4.)),
            )
            .child(
                switch_row(
                    "mode-common-enter",
                    ui_text!("common.enter_to_send"),
                    Some(ui_text!("common.shift_enter_newline")),
                    enter_to_send,
                    false,
                    palette,
                    scheme,
                    cx.listener(|this, &next, window, cx| {
                        this.patch_settings(|settings| {
                            settings.enter_to_send = next;
                        });
                        this.refresh_composer(window, cx);
                    }),
                )
                .pt(px(4.)),
            );

        let mut mode_section = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .py(px(16.))
            .border_t_1()
            .border_color(rgba_alpha(palette.border, 0.5))
            .child(
                div()
                    .mb(px(4.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(palette.muted_foreground.rgb()))
                    .child(ui_fmt!("mode_settings.mode_content.add_settings",
                        mode_label(mode)
                    )),
            );

        for &(key, label, options) in fields {
            let field_disabled = mode == Mode::Translate
                && match key {
                    "notes" => notes_disabled,
                    "preserveTokens" => translation_only,
                    _ => false,
                };
            let current = turn_config::string(values, key, options[0]);
            if options.len() == 2
                && options.contains(&preferences::ENABLED)
                && options.contains(&preferences::DISABLED)
            {
                mode_section = mode_section.child(
                    switch_row(
                        SharedString::from(format!("mode-field-{key}")),
                        label,
                        None,
                        current == preferences::ENABLED,
                        field_disabled,
                        palette,
                        scheme,
                        cx.listener(move |this, &checked, window, cx| {
                            let val = if checked {
                                preferences::ENABLED
                            } else {
                                preferences::DISABLED
                            };
                            this.patch_settings(|settings| {
                                mode_value(settings, mode)[key] = json!(val)
                            });
                            this.refresh_composer(window, cx);
                        }),
                    )
                    .min_h(px(48.))
                    .py(px(8.)),
                );
            } else {
                let idx = options.iter().position(|o| *o == current).unwrap_or(0);
                mode_section = mode_section.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.))
                        .py(px(8.))
                        .when(field_disabled, |el| el.opacity(0.5))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(label),
                        )
                        .child(
                            mumo_segmented(
                                SharedString::from(format!("mode-seg-{key}")),
                                options.iter().copied().map(preferences::label),
                                idx,
                                palette,
                            )
                            .disabled(field_disabled)
                            .on_select(cx.listener(
                                move |this, &picked, window, cx| {
                                    if let Some(&val) = options.get(picked) {
                                        this.patch_settings(|settings| {
                                            mode_value(settings, mode)[key] = json!(val)
                                        });
                                        this.refresh_composer(window, cx);
                                    }
                                },
                            )),
                        ),
                );
            }
        }

        div()
            .relative()
            .min_h_0()
            .child(
                div()
                    .id("mode-settings-scroll")
                    .w_full()
                    .max_h(max_height)
                    .overflow_y_scroll()
                    .smooth_scroll(&scroll)
                    .px(px(20.))
                    .when(translation_only, |col| {
                        col.child(
                            div().pt(px(16.)).child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(8.))
                                    .px(px(14.))
                                    .py(px(10.))
                                    .rounded(px(16.))
                                    .bg(rgba_alpha(palette.muted, 0.60))
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(rgb(palette.muted_foreground.rgb()))
                                    .child(div().pt(px(1.)).child(icon(I::Info, 15.)))
                                    .child(
                                        ui_text!("mode_settings.mode_content.model_translation_settings_error"),
                                    ),
                            ),
                        )
                    })
                    .child(common_section)
                    .child(mode_section),
            )
            .child(Scrollbar::vertical(&scroll))
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
fn switch_row(
    id: impl Into<gpui_kit::ElementId>,
    label: &'static str,
    desc: Option<&'static str>,
    checked: bool,
    disabled: bool,
    palette: &ThemePalette,
    scheme: mumo_core::theme::ColorScheme,
    on_toggle: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Div {
    let id = id.into();
    let switch_label = crate::components::keyed_id("mode-switch-label", &id);
    let on_toggle = Rc::new(on_toggle);
    let on_label = on_toggle.clone();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .when(disabled, |row| row.opacity(0.5))
        .child(
            div()
                .id(switch_label)
                .when(!disabled, |label| {
                    label.cursor_pointer().on_click(move |_, window, cx| {
                        on_label(&!checked, window, cx);
                    })
                })
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label),
                )
                .when_some(desc, |col, text| {
                    col.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(palette.muted_foreground.rgb()))
                            .child(text),
                    )
                }),
        )
        .child(
            mumo_switch(id, checked, palette, scheme)
                .disabled(disabled)
                .accessibility_label(label)
                .on_toggle(move |next, window, cx| on_toggle(next, window, cx)),
        )
}
