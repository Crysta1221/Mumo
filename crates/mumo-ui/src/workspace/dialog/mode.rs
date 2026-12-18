use crate::components::SmoothScrollExt;
use crate::preferences;
use std::rc::Rc;

use super::super::Workspace;
use super::Dialog;
use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon, icon_weighted},
    components::{SelectOption, SelectSize, mumo_segmented, mumo_select, mumo_switch},
    composer::mode_label,
    motion::{hover_bg, rgba_alpha},
    typography::{TextRole, TextRoleExt},
};
use gpui_kit::{
    Anchor, AnyElement, App, Axis, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
    base::{Radio, RadioGroup, Scrollbar},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    harness::types::{Approach, DetailLevel},
    storage::{
        Mode, SettingsFile,
        config::{ModeOption, ModeSettings},
    },
    theme::{ColorScheme, ThemePalette},
};

const DETAIL_OPTS: [(DetailLevel, &str); 3] = [
    (DetailLevel::Concise, preferences::CONCISE),
    (DetailLevel::Standard, preferences::STANDARD),
    (DetailLevel::Detailed, preferences::DETAILED),
];

struct ModeDialogState<'a> {
    palette: &'a ThemePalette,
    scheme: ColorScheme,
    mode: Mode,
    mode_values: ModeSettings<'a>,
    translation_only: bool,
    glossary_disabled: bool,
    notes_disabled: bool,
    detail_disabled: bool,
    approach: Approach,
    detail: DetailLevel,
    glossary: bool,
    auto_mode: bool,
    enter_to_send: bool,
}

impl<'a> ModeDialogState<'a> {
    fn from_workspace(workspace: &'a Workspace) -> Self {
        let mode = workspace.mode;
        let common = workspace.settings.common_settings();
        let mode_values = workspace.settings.mode_settings(mode);
        let active = workspace.active_model(mode);
        let translation_only =
            mode == Mode::Translate && active.is_some_and(|m| m.target.translation_only);
        let supports_glossary =
            active.is_some_and(|m| matches!(m.local_profile.as_deref(), Some("hunyuan" | "index")));
        let has_notes_fallback = workspace.models.iter().any(|m| m.usable_in(Mode::Talk));

        Self {
            palette: &workspace.palette,
            scheme: workspace.scheme,
            mode,
            mode_values,
            translation_only,
            glossary_disabled: translation_only && !supports_glossary,
            notes_disabled: translation_only && !has_notes_fallback,
            detail_disabled: translation_only && !has_notes_fallback,
            approach: common.approach,
            detail: common.detail,
            glossary: common.glossary,
            auto_mode: common.auto_mode,
            enter_to_send: workspace.settings.enter_to_send,
        }
    }
}

impl Dialog {
    pub(super) fn mode_content(
        &self,
        workspace: &Workspace,
        max_height: gpui_kit::Pixels,
        cx: &Context<Workspace>,
    ) -> AnyElement {
        let state = ModeDialogState::from_workspace(workspace);
        let scroll = self.mode_scroll.clone();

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
                    .when(state.translation_only, |col| {
                        col.child(render_translation_only_notice(state.palette))
                    })
                    .child(render_common_section(&state, cx))
                    .child(render_mode_section(&state, cx)),
            )
            .child(Scrollbar::vertical(&scroll))
            .into_any_element()
    }
}

fn patch_setting(
    workspace: &mut Workspace,
    patch: impl FnOnce(&mut SettingsFile),
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    workspace.patch_settings(patch);
    workspace.refresh_composer(window, cx);
}

fn render_translation_only_notice(palette: &ThemePalette) -> Div {
    div().pt(px(16.)).child(
        div()
            .text_role(TextRole::Label)
            .flex()
            .items_start()
            .gap(px(8.))
            .px(px(14.))
            .py(px(10.))
            .rounded(px(16.))
            .bg(rgba_alpha(palette.muted, 0.60))
            .text_color(rgb(palette.muted_foreground.rgb()))
            .child(div().pt(px(1.)).child(icon(I::Info, 15.)))
            .child(ui_text!(
                "mode_settings.options.model_translation_settings_error"
            )),
    )
}

fn render_approach_cards(state: &ModeDialogState<'_>, cx: &Context<Workspace>) -> Div {
    let palette = state.palette;
    let hover = hover_bg(palette);
    let translation_only = state.translation_only;

    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_role(TextRole::InteractiveItem)
                .font_weight(FontWeight::MEDIUM)
                .when(translation_only, |el| el.opacity(0.5))
                .child(ui_text!("mode_settings.translation.approach_label")),
        )
        .child(
            RadioGroup::new("mode-approach")
                .axis(Axis::Horizontal)
                .grid()
                .grid_cols(2)
                .w_full()
                .gap(px(10.))
                .children(
                    [
                        (
                            Approach::Natural,
                            preferences::NATURAL,
                            I::Feather,
                            ui_text!("mode_settings.translation.natural_approach_desc"),
                        ),
                        (
                            Approach::Literal,
                            preferences::LITERAL,
                            I::Scales,
                            ui_text!("mode_settings.options.source"),
                        ),
                    ]
                    .into_iter()
                    .map(|(approach, val, glyph, desc)| {
                        let selected = state.approach == approach;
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
                            .min_w_0()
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
                                        patch_setting(
                                            this,
                                            |s| s.set_approach(approach),
                                            window,
                                            cx,
                                        );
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
                                            .text_role(TextRole::InteractiveItem)
                                            .flex_1()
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
                                    .text_role(TextRole::Helper)
                                    .text_color(rgb(palette.muted_foreground.rgb()))
                                    .w_full()
                                    .whitespace_normal()
                                    .child(desc),
                            )
                    }),
                ),
        )
}

fn render_common_section(state: &ModeDialogState<'_>, cx: &Context<Workspace>) -> Div {
    let palette = state.palette;
    let scheme = state.scheme;

    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .py(px(16.))
        .child(
            div()
                .text_role(TextRole::Label)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(palette.muted_foreground.rgb()))
                .child(ui_text!("mode_settings.options.settings")),
        )
        .child(render_approach_cards(state, cx))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.))
                .pt(px(4.))
                .when(state.detail_disabled, |el| el.opacity(0.5))
                .child(
                    div()
                        .text_role(TextRole::InteractiveItem)
                        .font_weight(FontWeight::MEDIUM)
                        .child(ui_text!("mode_settings.options.detail")),
                )
                .child(
                    mumo_select(
                        "mode-common-detail",
                        DETAIL_OPTS
                            .map(|(_, value)| SelectOption::new(value, preferences::label(value)))
                            .into(),
                        DETAIL_OPTS
                            .iter()
                            .find(|(detail, _)| *detail == state.detail)
                            .map_or(preferences::STANDARD, |(_, value)| *value),
                        palette,
                        scheme,
                    )
                    .size(SelectSize::Sm)
                    .min_w(112.)
                    .anchor(Anchor::TopRight)
                    .accessibility_label(ui_text!("mode_settings.options.detail"))
                    .disabled(state.detail_disabled)
                    .on_change(cx.listener(
                        |this, next: &String, window, cx| {
                            if let Some(&(detail, _)) = DETAIL_OPTS
                                .iter()
                                .find(|(_, value)| *value == next.as_str())
                            {
                                patch_setting(this, |s| s.set_detail(detail), window, cx);
                            }
                        },
                    )),
                ),
        )
        .child(
            switch_row(
                "mode-common-glossary",
                ui_text!("mode_settings.options.term"),
                Some(ui_text!("mode_settings.options.output")),
                state.glossary,
                state.glossary_disabled,
                palette,
                scheme,
                cx.listener(|this, &next, window, cx| {
                    patch_setting(this, |s| s.set_glossary_enabled(next), window, cx);
                }),
            )
            .pt(px(4.)),
        )
        .child(
            switch_row(
                "mode-common-automode",
                ui_text!("mode_settings.mode_detection.auto_switch"),
                Some(ui_text!("mode_settings.options.support_input_translation")),
                state.auto_mode,
                state.translation_only,
                palette,
                scheme,
                cx.listener(|this, &next, window, cx| {
                    patch_setting(this, |s| s.set_auto_mode(next), window, cx);
                }),
            )
            .pt(px(4.)),
        )
        .child(
            switch_row(
                "mode-common-enter",
                ui_text!("common.enter_to_send"),
                Some(ui_text!("common.shift_enter_newline")),
                state.enter_to_send,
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
        )
}

fn render_mode_section(state: &ModeDialogState<'_>, cx: &Context<Workspace>) -> Div {
    let palette = state.palette;
    let scheme = state.scheme;
    let mode = state.mode;

    let fields: &[(ModeOption, &str)] = match mode {
        Mode::Translate => &[
            (
                ModeOption::Notes,
                ui_text!("mode_settings.translation.include_translator_notes"),
            ),
            (
                ModeOption::PreserveTokens,
                ui_text!("mode_settings.translation.preserve_code_and_variables"),
            ),
            (
                ModeOption::AutoVerifyBack,
                ui_text!("mode_settings.options.back_translation"),
            ),
        ],
        Mode::Talk => &[
            (
                ModeOption::Examples,
                ui_text!("mode_settings.options.example"),
            ),
            (
                ModeOption::Variants,
                ui_text!("mode_settings.translation.alternative_count"),
            ),
        ],
        Mode::Learn => &[
            (ModeOption::LearnKind, ui_text!("mode_settings.kind")),
            (ModeOption::LearnLevel, ui_text!("mode_settings.level")),
            (
                ModeOption::Suggestion,
                ui_text!("mode_settings.translation.natural_suggestions"),
            ),
            (
                ModeOption::ReadingAid,
                ui_text!("mode_settings.options.pronunciation"),
            ),
        ],
    };

    let mut section = div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .py(px(16.))
        .border_t_1()
        .border_color(rgba_alpha(palette.border, 0.5))
        .child(
            div()
                .text_role(TextRole::Label)
                .mb(px(4.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(palette.muted_foreground.rgb()))
                .child(ui_fmt!(
                    "mode_settings.options.add_settings",
                    mode_label(mode)
                )),
        );

    for &(field, label) in fields {
        let field_disabled = match field {
            ModeOption::Notes => state.notes_disabled,
            ModeOption::PreserveTokens => state.translation_only,
            _ => false,
        };
        let key = field.key();
        let options = field.choices();
        let current = state.mode_values.option(field);
        if options.len() == 2
            && options.contains(&preferences::ENABLED)
            && options.contains(&preferences::DISABLED)
        {
            section = section.child(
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
                        patch_setting(this, |s| s.set_mode_option(mode, field, val), window, cx);
                    }),
                )
                .min_h(px(48.))
                .py(px(8.)),
            );
        } else {
            let idx = options.iter().position(|o| *o == current).unwrap_or(0);
            section = section.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .py(px(8.))
                    .when(field_disabled, |el| el.opacity(0.5))
                    .child(
                        div()
                            .text_role(TextRole::InteractiveItem)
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
                                    patch_setting(
                                        this,
                                        |s| s.set_mode_option(mode, field, val),
                                        window,
                                        cx,
                                    );
                                }
                            },
                        )),
                    ),
            );
        }
    }

    section
}

#[allow(clippy::too_many_arguments)]
fn switch_row(
    id: impl Into<gpui_kit::ElementId>,
    label: &'static str,
    desc: Option<&'static str>,
    checked: bool,
    disabled: bool,
    palette: &ThemePalette,
    scheme: ColorScheme,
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
                        .text_role(TextRole::InteractiveItem)
                        .font_weight(FontWeight::MEDIUM)
                        .child(label),
                )
                .when_some(desc, |col, text| {
                    col.child(
                        div()
                            .text_role(TextRole::Helper)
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
