use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
    base::{Button, Scrollbar, ScrollbarMode},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    byok::managed_local::{
        self, Repository, Variant, default_selected_variant, estimate_download_size,
        format_progress, format_size, is_platform_supported, recommended_variant,
        repository_terms_url, variant_quantization_label,
    },
    paths::AppPaths,
    theme::{ColorScheme, ThemePalette},
};

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, DialogSize, SmoothScrollExt, mumo_button, mumo_dialog,
        mumo_icon_button, mumo_progress, reveal::reveal_lazy, scroll_to_smooth_item,
    },
    motion::{hover_bg, rgba_alpha},
    settings::parts::surface_border,
    turn_config::local_model_label,
};

use super::{
    LocalDownloadProgress, LocalModelHost, LocalModelsState, catalog::RECOMMENDED_LOCAL_MODELS,
};

/// Returns whether the quantization picker/change toggle should be shown (hidden for single candidate).
pub(crate) fn should_show_quantization_picker(variants: &[Variant]) -> bool {
    variants.len() > 1
}

/// Returns the localized download phase label for a `Progress::phase` value.
pub(crate) fn download_phase_label(phase: &str) -> &'static str {
    match phase {
        "prepare" => ui_text!("settings.providers.local_models.phase_prepare"),
        "runtime" => ui_text!("settings.providers.local_models.phase_runtime"),
        "extracting" => ui_text!("settings.providers.local_models.phase_extracting"),
        "model" => ui_text!("settings.providers.local_models.phase_model"),
        "verifying" => ui_text!("settings.providers.local_models.phase_verifying"),
        "downloading" => ui_text!("settings.providers.local_models.phase_downloading"),
        _ => ui_text!("settings.providers.local_models.phase_downloading"),
    }
}

/// Formats the total download size copy for a selected variant, reflecting whether the runtime is already installed.
pub(crate) fn download_total_summary(paths: &AppPaths, model_bytes: u64) -> String {
    let estimate = estimate_download_size(paths, model_bytes);
    download_total_summary_for_estimate(estimate)
}

pub(super) fn download_total_summary_for_estimate(
    estimate: managed_local::DownloadSizeEstimate,
) -> String {
    if estimate.runtime_bytes > 0 {
        ui_fmt!(
            "settings.providers.local_models.download_total_with_runtime",
            total = format_size(estimate.total_bytes),
            model = format_size(estimate.model_bytes),
            runtime = format_size(estimate.runtime_bytes)
        )
    } else if estimate.runtime_installed {
        ui_fmt!(
            "settings.providers.local_models.download_total_model_only",
            total = format_size(estimate.total_bytes)
        )
    } else {
        format_size(estimate.total_bytes)
    }
}

/// Both entry points use the same reveal motion, but the list scrolls independently.
fn render_repository_picker<T: LocalModelHost>(
    id_prefix: &'static str,
    paths: &AppPaths,
    repo: &Repository,
    state: &LocalModelsState,
    palette: &ThemePalette,
    cx: &Context<T>,
) -> AnyElement {
    let p = *palette;
    let active_variant = selected_index(&repo.variants, state.selected_variant.as_deref())
        .map(|index| &repo.variants[index]);
    let can_change = should_show_quantization_picker(&repo.variants);
    let model = RECOMMENDED_LOCAL_MODELS
        .iter()
        .find(|model| model.repo.eq_ignore_ascii_case(&repo.repo));
    let terms_url = model
        .map(|model| model.terms_url.to_owned())
        .unwrap_or_else(|| repository_terms_url(&repo.repo));
    let platform_ok = is_platform_supported();
    let mut container = div().flex().flex_col().gap(px(10.));

    // Repository header & terms/license link
    container = container.child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(8.))
            .child(
                div()
                    .text_role(TextRole::Helper)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(SharedString::from(
                        model.map_or(repo.repo.as_str(), |m| m.title).to_owned(),
                    )),
            )
            .child({
                let url = terms_url;
                mumo_button(
                    SharedString::from(format!("{id_prefix}-terms")),
                    ButtonVariant::Link,
                    ButtonSize::Xs,
                    &p,
                )
                .child(icon(I::ArrowSquareOut, 13.))
                .text_label(ui_text!("settings.providers.local_models.terms_link"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Err(err) = open::that(&url) {
                        this.local_error(
                            ui_fmt!(
                                "settings.providers.local_models.terms_open_error",
                                err = err
                            ),
                            cx,
                        );
                    }
                }))
            }),
    );

    if let Some(variant) = active_variant {
        let quant = variant_quantization_label(variant);
        let total_summary = download_total_summary(paths, variant.size);

        let mut summary_card = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(surface_border(&p))
            .bg(rgba_alpha(p.card, 0.72));

        summary_card = summary_card.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_role(TextRole::Label)
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(ui_text!("settings.providers.local_models.quantization")),
                        )
                        .child(
                            div()
                                .text_role(TextRole::Secondary)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.foreground.rgb()))
                                .child(SharedString::from(quant)),
                        ),
                )
                .when(can_change, |row| {
                    row.child(
                        mumo_button(
                            SharedString::from(format!("{id_prefix}-quant-change")),
                            ButtonVariant::Outline,
                            ButtonSize::Xs,
                            &p,
                        )
                        .text_label(ui_text!("settings.providers.local_models.change"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(state) = this.local_state()
                                && !state.is_busy()
                            {
                                state.variant_picker_open = !state.variant_picker_open;
                                if state.variant_picker_open
                                    && let Some(repo) = &state.repository
                                    && let Some(index) = selected_index(
                                        &repo.variants,
                                        state.selected_variant.as_deref(),
                                    )
                                {
                                    scroll_to_smooth_item(&state.variants_scroll, index);
                                }
                                cx.notify();
                            }
                        })),
                    )
                }),
        );

        // Total download size line (immediately updates on quantization switch)
        summary_card = summary_card.child(
            div()
                .text_role(TextRole::Helper)
                .text_color(rgb(p.foreground.rgb()))
                .child(SharedString::from(total_summary)),
        );

        let mut quantization = div().flex().flex_col().child(summary_card);
        if can_change {
            let weak = cx.entity().downgrade();
            quantization = quantization.child(
                reveal_lazy(
                    "local-quantization-reveal",
                    state.variant_picker_open,
                    move |_, cx| {
                        weak.update(cx, |this, cx| {
                            let Some(state) = this.local_state() else {
                                return div().into_any_element();
                            };
                            state.variant_list(id_prefix, &p, cx)
                        })
                        .unwrap_or_else(|_| div().into_any_element())
                    },
                )
                .scroll_to_bottom_on_open(&state.picker_scroll),
            );
        }
        container = container.child(quantization);
    }

    if !platform_ok {
        container = container.child(
            div()
                .text_role(TextRole::Helper)
                .text_color(rgb(p.status.warn.color.rgb()))
                .child(ui_text!(
                    "settings.providers.local_models.unsupported_platform"
                )),
        );
    }

    // Keep the install action reachable even on a short window or with wrapped copy.
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .gap(px(10.))
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .min_h_0()
                .child(
                    div()
                        .id("local-picker-scroll")
                        .min_h_0()
                        .overflow_y_scroll()
                        .smooth_scroll(&state.picker_scroll)
                        .child(container),
                )
                .child(Scrollbar::vertical(&state.picker_scroll)),
        )
        .child(
            div().flex().flex_shrink_0().justify_end().child(
                mumo_button(
                    SharedString::from(format!("{id_prefix}-install")),
                    ButtonVariant::Default,
                    ButtonSize::Default,
                    &p,
                )
                .disabled(!platform_ok || active_variant.is_none())
                .when_else(
                    T::QUEUE_ONLY,
                    |button| {
                        button
                            .min_w(px(72.))
                            .text_label(ui_text!("onboarding.models.confirm_variant"))
                    },
                    |button| {
                        button
                            .child(icon(I::DownloadSimple, 15.))
                            .text_label(ui_text!(
                                "settings.providers.local_models.download_and_add"
                            ))
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| this.confirm_local_variant(cx))),
            ),
        )
        .into_any_element()
}

pub(super) fn selected_index(variants: &[Variant], file: Option<&str>) -> Option<usize> {
    let file = file
        .filter(|file| variants.iter().any(|v| v.file == *file))
        .or_else(|| default_selected_variant(variants).map(|v| v.file.as_str()))?;
    variants.iter().position(|v| v.file == file)
}

// Match the original two lines (13px and 11px at GPUI's default line height),
// plus their 2px gap, vertical padding and border. Wrapped rows may grow.
pub(super) const VARIANT_MIN_HEIGHT: f32 = 61.;
pub(super) const VARIANT_GAP: f32 = 6.;

pub(super) fn variant_viewport_height(count: usize) -> f32 {
    let visible = count.min(3);
    visible as f32 * VARIANT_MIN_HEIGHT + visible.saturating_sub(1) as f32 * VARIANT_GAP
}

impl LocalModelsState {
    fn variant_list<T: LocalModelHost>(
        &self,
        id_prefix: &'static str,
        palette: &ThemePalette,
        cx: &Context<T>,
    ) -> AnyElement {
        let Some(repo) = &self.repository else {
            return div().into_any_element();
        };
        let height = px(variant_viewport_height(repo.variants.len()));
        let mut rows = div()
            .id("local-variants")
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .smooth_scroll(&self.variants_scroll)
            .flex()
            .flex_col()
            .gap(px(VARIANT_GAP))
            .pr(px(12.));
        let selected = selected_index(&repo.variants, self.selected_variant.as_deref());
        let rec_file = recommended_variant(&repo.variants).map(|v| v.file.as_str());
        for (index, variant) in repo.variants.iter().enumerate() {
            let file = variant.file.clone();
            rows = rows.child(variant_row(
                id_prefix,
                index,
                variant,
                selected == Some(index),
                rec_file == Some(variant.file.as_str()),
                !self.variant_picker_open,
                palette,
                cx.listener(move |this, _, _, cx| {
                    if let Some(state) = this.local_state()
                        && state.variant_picker_open
                        && !state.is_busy()
                    {
                        state.selected_variant = Some(file.clone());
                        state.variant_picker_open = false;
                        cx.notify();
                    }
                }),
            ));
        }
        div()
            .pt(px(10.))
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex_shrink_0()
                    .h(height)
                    .child(rows)
                    .child(Scrollbar::vertical(&self.variants_scroll).mode(ScrollbarMode::Always)),
            )
            .into_any_element()
    }
}

/// Shared active download progress card with unified units and working cancel button.
fn render_download_progress(
    id_prefix: &'static str,
    active: &LocalDownloadProgress,
    palette: &ThemePalette,
    on_cancel: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let p = *palette;
    let frac = if active.total > 0 {
        Some((active.received as f32 / active.total as f32).clamp(0.0, 1.0))
    } else {
        None
    };
    let label = local_model_label(&active.file);
    let phase_label = download_phase_label(active.phase);
    let status_text = if active.total > 0 {
        let progress = format_progress(active.received, active.total);
        ui_fmt!(
            "settings.providers.local_models.download_progress_with_size",
            label = label,
            phase = phase_label,
            progress = progress
        )
    } else {
        ui_fmt!(
            "settings.providers.local_models.download_progress",
            label = label,
            phase = phase_label
        )
    };

    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(12.))
        .rounded(px(12.))
        .border_1()
        .border_color(surface_border(&p))
        .bg(rgba_alpha(p.muted, 0.7))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_role(TextRole::Helper)
                        .text_color(rgb(p.foreground.rgb()))
                        .child(SharedString::from(status_text)),
                )
                .child(
                    mumo_button(
                        SharedString::from(format!("{id_prefix}-cancel")),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        &p,
                    )
                    .text_label(ui_text!("common.cancel"))
                    .on_click(on_cancel),
                ),
        )
        .child(mumo_progress(
            SharedString::from(format!("{id_prefix}-dl-progress")),
            frac,
            &p,
        ))
        .into_any_element()
}

impl LocalModelsState {
    pub(crate) fn download_dialog<T: LocalModelHost>(
        &self,
        paths: &AppPaths,
        palette: &ThemePalette,
        scheme: ColorScheme,
        cx: &Context<T>,
    ) -> Option<AnyElement> {
        if !self.dialog_open() {
            return None;
        }
        let p = *palette;
        let id_prefix = "local-download";
        let body = if let Some(active) = &self.downloading {
            let id = active.id;
            render_download_progress(id_prefix, active, &p, move |_, _, _| {
                let _ = managed_local::local_model_cancel(id);
            })
        } else if let Some(repo) = &self.repository {
            render_repository_picker(id_prefix, paths, repo, self, &p, cx)
        } else {
            div()
                .text_role(TextRole::Secondary)
                .child(ui_text!("settings.providers.local_models.checking"))
                .into_any_element()
        };
        let content = div()
            .flex()
            .flex_col()
            .min_h_0()
            .p(px(24.))
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_role(TextRole::SmallHeading)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(ui_text!("settings.providers.local_models.add")),
                    )
                    .when(!self.is_busy(), |header| {
                        header.child(
                            mumo_icon_button(
                                "local-download-close",
                                I::X,
                                ui_text!("common.close"),
                                ButtonSize::IconSm,
                                &p,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(state) = this.local_state() {
                                    state.dismiss(cx);
                                    cx.notify();
                                }
                            })),
                        )
                    }),
            )
            .child(body);
        Some(
            mumo_dialog(
                "local-download-dialog",
                true,
                DialogSize::Center,
                &p,
                scheme,
                content,
            )
            .max_width(512.)
            .into_any_element(),
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn variant_row(
    id_prefix: &'static str,
    index: usize,
    variant: &Variant,
    selected: bool,
    recommended: bool,
    disabled: bool,
    palette: &ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let quant = variant_quantization_label(variant);
    let file_label = local_model_label(&variant.file);
    let size = format_size(variant.size);
    let hover = hover_bg(palette);
    Button::new((SharedString::from(format!("{id_prefix}-variant")), index))
        .accessibility_label(SharedString::from(format!("{quant} · {file_label}")))
        .disabled(disabled)
        .w_full()
        .min_h(px(VARIANT_MIN_HEIGHT))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .px(px(12.))
        .py(px(9.))
        .rounded(px(12.))
        .border_1()
        .border_color(if selected {
            rgb(palette.primary.rgb())
        } else {
            rgb(palette.border.rgb())
        })
        .bg(if selected {
            rgba_alpha(palette.primary, 0.10)
        } else {
            rgba_alpha(palette.card, 0.6)
        })
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(on_click)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_role(TextRole::Secondary)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(palette.foreground.rgb()))
                                .child(SharedString::from(quant)),
                        )
                        .when(recommended, |row| {
                            row.child(
                                div()
                                    .px(px(7.))
                                    .py(px(1.))
                                    .rounded_full()
                                    .bg(rgba_alpha(palette.primary, 0.14))
                                    .text_color(rgb(palette.primary.rgb()))
                                    .text_role(TextRole::CompactBadge)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(ui_text!(
                                        "settings.providers.local_models.recommended_badge"
                                    )),
                            )
                        }),
                )
                .child(
                    div()
                        .truncate()
                        .text_role(TextRole::Caption)
                        .text_color(rgb(palette.muted_foreground.rgb()))
                        .child(SharedString::from(file_label)),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_role(TextRole::Helper)
                .text_color(rgb(palette.muted_foreground.rgb()))
                .child(SharedString::from(size)),
        )
        .into_any_element()
}
