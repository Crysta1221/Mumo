use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Window,
    base::{
        Button, Scrollbar, ScrollbarMode,
        input::{Input, InputEvent, InputState},
    },
    div, phi,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    byok::managed_local::{
        self, InstalledModel, PLAMO_0_8B_TERMS_URL, PRIMARY_LOCAL_MODEL_REPO, Progress, Repository,
        Variant, default_selected_variant, estimate_download_size, format_progress, format_size,
        is_platform_supported, recommended_variant, repository_terms_url,
        variant_quantization_label,
    },
    paths::AppPaths,
    theme::{ColorScheme, ThemePalette},
};
use tokio::runtime::Handle as TokioHandle;
use uuid::Uuid;

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, DialogSize, SmoothScrollExt, button::row_button,
        grouped_card::GroupedCardRow, mumo_button, mumo_dialog, mumo_icon_button, mumo_progress,
        reveal::reveal_lazy, scroll_to_smooth_item,
    },
    motion::{hover_bg, rgba_alpha},
    turn_config::local_model_label,
};

use crate::settings::parts::{
    field_label, group_surface, input_shell, row_copy, section_heading, settings_group,
    surface_border,
};

/// Host-specific actions; browsing and download presentation are identical in both views.
pub(crate) trait LocalModelHost: Sized + 'static {
    fn local_state(&mut self) -> Option<&mut LocalModelsState>;
    fn local_runtime(&self) -> TokioHandle;
    fn local_error(&mut self, message: String, cx: &mut Context<Self>);
    fn local_paths(&self) -> &AppPaths;
    fn local_status(&mut self, message: String, cx: &mut Context<Self>);
    fn local_model_installed(&mut self, id: &str, cx: &mut Context<Self>) -> std::io::Result<()>;
    fn navigate_local(&mut self, page: LocalPage, window: &mut Window, cx: &mut Context<Self>);

    fn start_download(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.local_state() else {
            return;
        };
        if state.is_busy() {
            return;
        }
        let (Some(repo), Some(file)) = (&state.repository, state.selected_variant.clone()) else {
            return;
        };
        let (source, revision) = (repo.repo.clone(), repo.revision.clone());
        let id = Uuid::new_v4();
        state.variant_picker_open = false;
        state.downloading = Some(LocalDownloadProgress::new(id, file.clone()));
        state.set_inputs_disabled(true, cx);
        cx.notify();

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let paths = self.local_paths().clone();
        let task = self.local_runtime().spawn(async move {
            managed_local::local_model_install(&paths, id, source, revision, file, tx).await
        });
        cx.spawn(async move |weak, cx| {
            while let Some(progress) = rx.recv().await {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(state) = this.local_state()
                        && let Some(active) = &mut state.downloading
                        && active.id == id
                    {
                        active.apply(progress);
                        cx.notify();
                    }
                });
            }
            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                let paths = this.local_paths().clone();
                let Some(state) = this.local_state() else {
                    return;
                };
                if state.downloading.as_ref().is_none_or(|job| job.id != id) {
                    return;
                }
                state.downloading = None;
                // Keep the selected variant open for retry on failure or cancellation.
                if let Ok(Some(_)) = &result {
                    state.dismiss(cx);
                    if let Err(error) = state.reload(&paths) {
                        this.local_error(error, cx);
                        return;
                    }
                }
                match download_feedback(result, |id| this.local_model_installed(id, cx)) {
                    Ok(message) => this.local_status(message, cx),
                    Err(error) => this.local_error(error, cx),
                }
            });
        })
        .detach();
    }

    fn inspect_input(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.local_state() else {
            return;
        };
        if state.page != LocalPage::HuggingFace {
            return;
        }
        let repo = state.repo_input.read(cx).value().trim().to_owned();
        self.inspect_repo(repo, cx);
    }

    fn inspect_repo(&mut self, repo: String, cx: &mut Context<Self>) {
        let Some(state) = self.local_state() else {
            return;
        };
        if state.dialog_open()
            || (state.page == LocalPage::Recommended && installed_repo(&state.installed, &repo))
        {
            return;
        }
        if repo.is_empty() {
            self.local_error(
                ui_text!("settings.providers.inspect_local_repo.input_required").to_owned(),
                cx,
            );
            return;
        }
        state.picker_scroll = ScrollHandle::new();
        state.variants_scroll = ScrollHandle::new();
        state.inspecting = true;
        state.set_inputs_disabled(true, cx);
        cx.notify();

        let task = self
            .local_runtime()
            .spawn(async move { managed_local::local_model_variants(repo).await });
        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                let Some(state) = this.local_state() else {
                    return;
                };
                state.inspecting = false;
                match result {
                    Ok(repository) => {
                        state.selected_variant = preferred_variant_file(&repository.variants);
                        state.repository = Some(repository);
                    }
                    Err(err) => {
                        state.set_inputs_disabled(false, cx);
                        this.local_error(err, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn download_feedback(
    result: Result<Option<InstalledModel>, String>,
    assign: impl FnOnce(&str) -> std::io::Result<()>,
) -> Result<String, String> {
    let Some(model) = result? else {
        return Ok(ui_text!("settings.providers.start_local_download.done").to_owned());
    };
    let label = local_model_label(&model.file);
    assign(&model.id).map_err(|error| {
        ui_fmt!(
            "settings.providers.start_local_download.assignment_failed",
            label = label,
            error = error
        )
    })?;
    Ok(ui_fmt!(
        "settings.providers.start_local_download.add_done",
        label = label
    ))
}

fn read_installed(paths: &AppPaths) -> Result<Vec<InstalledModel>, String> {
    managed_local::local_models_list(paths).map_err(|error| {
        ui_fmt!(
            "settings.providers.local_models_subpage.list_error",
            error = error
        )
    })
}

pub(crate) fn installed_count(paths: &AppPaths) -> Option<usize> {
    managed_local::local_models_list(paths)
        .ok()
        .map(|list| list.len())
}

/// Shared download progress state usable in both Settings and Onboarding.
#[derive(Clone, Debug)]
pub(crate) struct LocalDownloadProgress {
    pub(crate) id: Uuid,
    pub(crate) file: String,
    pub(crate) phase: &'static str,
    pub(crate) received: u64,
    pub(crate) total: u64,
}

impl LocalDownloadProgress {
    pub(crate) fn new(id: Uuid, file: String) -> Self {
        Self {
            id,
            file,
            phase: "prepare",
            received: 0,
            total: 0,
        }
    }

    pub(crate) fn apply(&mut self, progress: Progress) {
        self.phase = progress.phase;
        self.received = progress.received;
        self.total = progress.total;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LocalPage {
    Library,
    Recommended,
    HuggingFace,
}

pub(crate) struct LocalModelsState {
    pub(crate) page: LocalPage,
    pub(crate) repo_input: Entity<InputState>,
    pub(crate) installed: Vec<InstalledModel>,
    pub(crate) repository: Option<Repository>,
    pub(crate) selected_variant: Option<String>,
    pub(crate) variant_picker_open: bool,
    pub(crate) inspecting: bool,
    pub(crate) downloading: Option<LocalDownloadProgress>,
    pub(crate) deleting: Option<(String, String)>,
    pub(crate) scroll: ScrollHandle,
    picker_scroll: ScrollHandle,
    variants_scroll: ScrollHandle,
}

fn installed_repo(installed: &[InstalledModel], repo: &str) -> bool {
    installed
        .iter()
        .any(|model| model.repo.eq_ignore_ascii_case(repo))
}

impl LocalModelsState {
    pub(crate) fn dialog_open(&self) -> bool {
        self.is_busy() || self.repository.is_some()
    }

    pub(crate) fn dismiss(&mut self, cx: &mut App) -> bool {
        if !self.dialog_open() {
            return false;
        }
        if !self.is_busy() {
            self.repository = None;
            self.selected_variant = None;
            self.variant_picker_open = false;
            self.set_inputs_disabled(false, cx);
        }
        true
    }

    pub(crate) fn navigate(&mut self, page: LocalPage) {
        self.page = page;
        self.scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
        self.repository = None;
        self.selected_variant = None;
        self.variant_picker_open = false;
    }

    pub(crate) fn new<T: LocalModelHost>(
        paths: &AppPaths,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Result<Self, String> {
        let installed = read_installed(paths)?;
        let repo_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(ui_text!("settings.providers.new.placeholder"))
        });
        cx.subscribe_in(
            &repo_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && !state.read(cx).is_composing()
                {
                    this.inspect_input(cx);
                }
            },
        )
        .detach();
        Ok(Self {
            page: LocalPage::Library,
            repo_input,
            installed,
            repository: None,
            selected_variant: None,
            variant_picker_open: false,
            inspecting: false,
            downloading: None,
            deleting: None,
            scroll: ScrollHandle::new(),
            picker_scroll: ScrollHandle::new(),
            variants_scroll: ScrollHandle::new(),
        })
    }

    pub(crate) fn reload(&mut self, paths: &AppPaths) -> Result<(), String> {
        self.installed = read_installed(paths)?;
        Ok(())
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.inspecting || self.downloading.is_some()
    }

    pub(crate) fn set_inputs_disabled(&self, disabled: bool, cx: &mut App) {
        self.repo_input
            .update(cx, |input, cx| input.set_disabled(disabled, cx));
    }
}

struct RecommendedLocalModel {
    pub(crate) repo: &'static str,
    pub(crate) title: &'static str,
    pub(crate) translation_only: bool,
    pub(crate) terms_url: &'static str,
    pub(crate) description: fn() -> &'static str,
}

const RECOMMENDED_LOCAL_MODELS: [RecommendedLocalModel; 4] = [
    RecommendedLocalModel {
        repo: PRIMARY_LOCAL_MODEL_REPO,
        title: "PLaMo 3 Translate 0.8B",
        translation_only: true,
        terms_url: PLAMO_0_8B_TERMS_URL,
        description: || ui_text!("settings.providers.local_models_subpage.recommended_plamo_0_8b"),
    },
    RecommendedLocalModel {
        repo: "pfnet/plamo-3-translate-2b-GGUF",
        title: "PLaMo 3 Translate 2B",
        translation_only: true,
        terms_url: "https://huggingface.co/pfnet/plamo-3-translate-2b-GGUF/blob/main/README_ja.md",
        description: || ui_text!("settings.providers.local_models_subpage.recommended_plamo_2b"),
    },
    RecommendedLocalModel {
        repo: "tencent/Hy-MT2-1.8B-GGUF",
        title: "HY-MT2 1.8B",
        translation_only: true,
        terms_url: "https://huggingface.co/tencent/Hy-MT2-1.8B-GGUF",
        description: || ui_text!("settings.providers.local_models_subpage.recommended_hy_mt2"),
    },
    RecommendedLocalModel {
        repo: "Qwen/Qwen3-4B-GGUF",
        title: "Qwen3 4B",
        translation_only: false,
        terms_url: "https://huggingface.co/Qwen/Qwen3-4B-GGUF",
        description: || ui_text!("settings.providers.local_models_subpage.recommended_qwen3_4b"),
    },
];

/// Returns the default preselected variant filename (`Q4_K_M` when present, otherwise first candidate).
/// Note: Use `managed_local::recommended_variant` / `is_recommended_variant` when deciding whether
/// to display a "推奨" (Recommended) badge so repositories without `Q4_K_M` are never falsely marked.
pub(crate) fn preferred_variant_file(variants: &[Variant]) -> Option<String> {
    default_selected_variant(variants).map(|v| v.file.clone())
}

/// Returns whether the quantization picker/change toggle should be shown (hidden for single candidate).
pub(crate) fn should_show_quantization_picker(variants: &[Variant]) -> bool {
    variants.len() > 1
}

/// Returns the localized download phase label for a `Progress::phase` value.
pub(crate) fn download_phase_label(phase: &str) -> &'static str {
    match phase {
        "prepare" => ui_text!("settings.providers.local_models_subpage.phase_prepare"),
        "runtime" => ui_text!("settings.providers.local_models_subpage.phase_runtime"),
        "extracting" => ui_text!("settings.providers.local_models_subpage.phase_extracting"),
        "model" => ui_text!("settings.providers.local_models_subpage.phase_model"),
        "verifying" => ui_text!("settings.providers.local_models_subpage.label_2"),
        "downloading" => ui_text!("settings.providers.local_models_subpage.label_3"),
        _ => ui_text!("settings.providers.local_models_subpage.label_3"),
    }
}

/// Formats the total download size copy for a selected variant, reflecting whether the runtime is already installed.
pub(crate) fn download_total_summary(paths: &AppPaths, model_bytes: u64) -> String {
    let estimate = estimate_download_size(paths, model_bytes);
    download_total_summary_for_estimate(estimate)
}

fn download_total_summary_for_estimate(estimate: managed_local::DownloadSizeEstimate) -> String {
    if estimate.runtime_bytes > 0 {
        ui_fmt!(
            "settings.providers.local_models_subpage.download_total_with_runtime",
            total = format_size(estimate.total_bytes),
            model = format_size(estimate.model_bytes),
            runtime = format_size(estimate.runtime_bytes)
        )
    } else if estimate.runtime_installed {
        ui_fmt!(
            "settings.providers.local_models_subpage.download_total_model_only",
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
                    .text_size(px(12.))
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
                .child(ui_text!(
                    "settings.providers.local_models_subpage.terms_link"
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Err(err) = open::that(&url) {
                        this.local_error(
                            ui_fmt!(
                                "settings.providers.local_models_subpage.terms_open_error",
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
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(ui_text!(
                                    "settings.providers.local_models_subpage.quantization"
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(13.))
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
                        .child(ui_text!("settings.providers.local_models_subpage.change"))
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
                .text_size(px(12.))
                .line_height(px(17.))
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
                .text_size(px(12.))
                .line_height(px(17.))
                .text_color(rgb(p.status.warn.color.rgb()))
                .child(ui_text!(
                    "settings.providers.local_models_subpage.unsupported_platform"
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
                .child(icon(I::DownloadSimple, 15.))
                .child(ui_text!("settings.providers.local_models_subpage.add"))
                .on_click(cx.listener(|this, _, _, cx| this.start_download(cx))),
            ),
        )
        .into_any_element()
}

fn selected_index(variants: &[Variant], file: Option<&str>) -> Option<usize> {
    let file = file
        .filter(|file| variants.iter().any(|v| v.file == *file))
        .or_else(|| default_selected_variant(variants).map(|v| v.file.as_str()))?;
    variants.iter().position(|v| v.file == file)
}

// Match the original two lines (13px and 11px at GPUI's default line height),
// plus their 2px gap, vertical padding and border. Wrapped rows may grow.
const VARIANT_MIN_HEIGHT: f32 = 61.;
const VARIANT_GAP: f32 = 6.;

fn variant_viewport_height(count: usize) -> f32 {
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
            "settings.providers.local_models_subpage.download_progress_with_size",
            label = label,
            phase = phase_label,
            progress = progress
        )
    } else {
        ui_fmt!(
            "settings.providers.local_models_subpage.download_progress",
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
                        .text_size(px(12.))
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
                    .child(ui_text!("common.cancel"))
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

impl LocalPage {
    pub(crate) fn title(self, library_title: &'static str) -> &'static str {
        match self {
            Self::Library => library_title,
            Self::Recommended => {
                ui_text!("settings.providers.local_models_subpage.recommended_title")
            }
            Self::HuggingFace => ui_text!("settings.providers.local_models_subpage.hugging_face"),
        }
    }
}

impl LocalModelsState {
    pub(crate) fn catalog<T: LocalModelHost>(
        &self,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> AnyElement {
        let p = *palette;
        let busy = self.dialog_open();
        match self.page {
            LocalPage::Library => {
                let options = [
                    (
                        LocalPage::Recommended,
                        ui_text!("settings.providers.local_models_subpage.browse"),
                        ui_text!("settings.providers.local_models_subpage.recommended_desc"),
                    ),
                    (
                        LocalPage::HuggingFace,
                        ui_text!("settings.providers.local_models_subpage.hugging_face"),
                        ui_text!("settings.providers.local_models_subpage.gguf_add"),
                    ),
                ];
                let mut card = group_surface(&p);
                for (index, (page, label, description)) in options.into_iter().enumerate() {
                    card = card.child(
                        grouped_button("local-category", index, options.len(), &p, window, cx)
                            .disabled(busy)
                            .accessibility_label(label)
                            .child(row_copy(label, Some(description), &p))
                            .child(icon(I::CaretRight, 16.))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.navigate_local(page, window, cx)
                            })),
                    );
                }
                settings_group(
                    section_heading().child(ui_text!(
                        "settings.providers.local_models_subpage.model_add"
                    )),
                    card,
                )
                .into_any_element()
            }
            LocalPage::Recommended => {
                let mut card = group_surface(&p);
                for (index, item) in RECOMMENDED_LOCAL_MODELS.iter().enumerate() {
                    let is_installed = installed_repo(&self.installed, item.repo);
                    let repo_id = item.repo;
                    let tag = if item.translation_only {
                        ui_text!(
                            "settings.providers.local_models_subpage.recommended_tag_translate"
                        )
                    } else {
                        ui_text!("settings.providers.local_models_subpage.recommended_tag_chat")
                    };

                    card = card.child(
                        grouped_button(
                            "local-rec",
                            index,
                            RECOMMENDED_LOCAL_MODELS.len(),
                            &p,
                            window,
                            cx,
                        )
                        .accessibility_label(item.title)
                        .disabled(busy || is_installed)
                        .when(is_installed, |row| {
                            row.bg(gpui_kit::Hsla::transparent_black())
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.inspect_repo(repo_id.to_owned(), cx)
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(3.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .flex_wrap()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(item.title),
                                        )
                                        .child(
                                            div()
                                                .px(px(7.))
                                                .py(px(1.))
                                                .rounded_full()
                                                .bg(rgba_alpha(p.primary, 0.12))
                                                .text_color(rgb(p.primary.rgb()))
                                                .text_size(px(10.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(tag),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(p.muted_foreground.rgb()))
                                        .child((item.description)()),
                                ),
                        )
                        .child(if is_installed {
                            div()
                                .px(px(9.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(rgba_alpha(p.primary, 0.15))
                                .text_color(rgb(p.primary.rgb()))
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(ui_text!(
                                    "settings.providers.local_models_subpage.installed_badge"
                                ))
                                .into_any_element()
                        } else {
                            div()
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(icon(I::ArrowRight, 15.))
                                .into_any_element()
                        }),
                    );
                }

                card.into_any_element()
            }
            LocalPage::HuggingFace => {
                let add_body = div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .p(px(16.))
                    .child(field_label(
                        ui_text!("settings.providers.local_models_subpage.field_label"),
                        &p,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div().flex_1().min_w_0().child(
                                    input_shell(&p, Input::new(&self.repo_input))
                                        .when(busy, |d| d.opacity(0.55)),
                                ),
                            )
                            .child(
                                mumo_button(
                                    "local-inspect",
                                    ButtonVariant::Secondary,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .disabled(busy)
                                .child(if self.inspecting {
                                    ui_text!("settings.providers.local_models_subpage.label")
                                } else {
                                    ui_text!("settings.providers.local_models_subpage.model")
                                })
                                .on_click(cx.listener(|this, _, _, cx| this.inspect_input(cx))),
                            ),
                    );

                group_surface(&p).child(add_body).into_any_element()
            }
        }
    }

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
                .text_size(px(13.))
                .child(ui_text!("settings.providers.local_models_subpage.label"))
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
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(ui_text!(
                                "settings.providers.local_models_subpage.model_add"
                            )),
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

fn grouped_button(
    id: &'static str,
    index: usize,
    count: usize,
    p: &ThemePalette,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::base::Button {
    row_button(
        (id, index),
        gpui_kit::Hsla::transparent_black(),
        rgb(p.foreground.rgb()).into(),
        p,
        window,
        cx,
    )
    .grouped_corners(index, count)
    .w_full()
    .min_h(px(64.))
    .flex()
    .items_center()
    .justify_between()
    .gap(px(12.))
    .px(px(16.))
    .py(px(12.))
    .when(index > 0, |row| {
        row.border_t_1().border_color(rgb(p.border.rgb()))
    })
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
        // Button defaults to 1em, which compresses both lines compared with a plain row.
        .line_height(phi())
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
                                .text_size(px(13.))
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
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(ui_text!(
                                        "settings.providers.local_models_subpage.recommended_badge"
                                    )),
                            )
                        }),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(rgb(palette.muted_foreground.rgb()))
                        .child(SharedString::from(file_label)),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(12.))
                .text_color(rgb(palette.muted_foreground.rgb()))
                .child(SharedString::from(size)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests;
