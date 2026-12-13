use crate::components::dialog::confirm_delete_dialog;

use std::{rc::Rc, sync::Arc};

use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, Focusable as _, FontWeight,
    InteractiveElement, IntoElement, ParentElement, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window,
    base::input::{Input, InputEvent, InputState},
    div,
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
    storage::SettingsFile,
    theme::ThemePalette,
};
use serde_json::{Value, json};
use tokio::runtime::Handle as TokioHandle;
use uuid::Uuid;

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{ButtonSize, ButtonVariant, mumo_button, mumo_progress, mumo_switch},
    motion::{hover_bg, rgba_alpha},
    turn_config::local_model_label,
};

use crate::settings::{
    SettingsChange, SettingsEvent, SettingsView,
    parts::{
        SETTINGS_CARD_RADIUS, back_button, empty_note, field_label, group_row, group_surface,
        input_shell, row_copy, section_heading, settings_group, settings_subpage, surface_border,
    },
};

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
enum LocalPage {
    Library,
    Recommended,
    HuggingFace,
}

pub(in crate::settings) struct LocalModelsState {
    page: LocalPage,
    pub(in crate::settings) repo_input: Entity<InputState>,
    pub(in crate::settings) installed: Vec<InstalledModel>,
    pub(in crate::settings) repository: Option<Repository>,
    pub(in crate::settings) selected_variant: Option<String>,
    pub(in crate::settings) variant_picker_open: bool,
    pub(in crate::settings) inspecting: bool,
    pub(in crate::settings) downloading: Option<LocalDownloadProgress>,
    pub(in crate::settings) deleting: Option<(String, String)>,
    pub(in crate::settings) scroll: ScrollHandle,
}

impl LocalModelsState {
    fn navigate(&mut self, page: LocalPage) {
        self.page = page;
        self.scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
        self.repository = None;
        self.selected_variant = None;
        self.variant_picker_open = false;
    }

    pub(in crate::settings) fn new(
        paths: &AppPaths,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Self {
        let repo_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(ui_text!("settings.providers.new.placeholder"))
        });
        cx.subscribe_in(
            &repo_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && !state.read(cx).is_composing()
                {
                    this.inspect_local_repo(cx);
                }
            },
        )
        .detach();
        let installed = managed_local::local_models_list(paths).unwrap_or_default();
        Self {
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
        }
    }

    pub(in crate::settings) fn reload(&mut self, paths: &AppPaths) {
        self.installed = managed_local::local_models_list(paths).unwrap_or_default();
    }

    pub(in crate::settings) fn is_busy(&self) -> bool {
        self.inspecting || self.downloading.is_some()
    }

    pub(in crate::settings) fn set_inputs_disabled(
        &self,
        disabled: bool,
        cx: &mut Context<SettingsView>,
    ) {
        self.repo_input
            .update(cx, |input, cx| input.set_disabled(disabled, cx));
    }
}

pub(crate) struct RecommendedLocalModel {
    pub(crate) repo: &'static str,
    pub(crate) title: &'static str,
    pub(crate) translation_only: bool,
    pub(crate) terms_url: &'static str,
    pub(crate) description: fn() -> &'static str,
}

pub(crate) const RECOMMENDED_LOCAL_MODELS: [RecommendedLocalModel; 4] = [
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

type PickerAction = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type SelectVariant = Box<dyn Fn(String, &ClickEvent, &mut Window, &mut App)>;
type TermsError = Box<dyn Fn(String, &mut Window, &mut App)>;

pub(crate) struct LocalPickerCallbacks {
    pub(crate) on_toggle_picker: PickerAction,
    pub(crate) on_select_variant: SelectVariant,
    pub(crate) on_start_download: PickerAction,
    pub(crate) on_open_terms_error: TermsError,
}

/// Shared picker for onboarding and settings.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_repository_picker(
    id_prefix: &'static str,
    paths: &AppPaths,
    repo: &Repository,
    selected_variant: Option<&str>,
    picker_open: bool,
    busy: bool,
    palette: &ThemePalette,
    callbacks: LocalPickerCallbacks,
) -> AnyElement {
    let LocalPickerCallbacks {
        on_toggle_picker,
        on_select_variant,
        on_start_download,
        on_open_terms_error,
    } = callbacks;
    let p = *palette;
    let active_variant = selected_variant
        .and_then(|file| repo.variants.iter().find(|v| v.file == file))
        .or_else(|| default_selected_variant(&repo.variants));
    let can_change = should_show_quantization_picker(&repo.variants);
    let show_candidates = can_change && picker_open;
    let model = RECOMMENDED_LOCAL_MODELS
        .iter()
        .find(|model| model.repo == repo.repo);
    let terms_url = model
        .map(|model| model.terms_url.to_owned())
        .unwrap_or_else(|| repository_terms_url(&repo.repo));
    let platform_ok = is_platform_supported();
    let on_select = Rc::new(on_select_variant);
    let on_terms_err = Rc::new(on_open_terms_error);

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
                let url = terms_url.clone();
                let on_err = on_terms_err.clone();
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
                .on_click(move |_, window, cx| {
                    if let Err(err) = open::that(&url) {
                        on_err(
                            ui_fmt!(
                                "settings.providers.local_models_subpage.terms_open_error",
                                err = err
                            ),
                            window,
                            cx,
                        );
                    }
                })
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
                        .disabled(busy)
                        .child(ui_text!("settings.providers.local_models_subpage.change"))
                        .on_click(on_toggle_picker),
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

        container = container.child(summary_card);
    }

    // Expandable candidate list (only when multiple variants exist and user clicked `変更`)
    if show_candidates {
        let mut variant_list = div().flex().flex_col().gap(px(6.));
        let rec_file = recommended_variant(&repo.variants).map(|v| v.file.as_str());
        for (index, variant) in repo.variants.iter().enumerate() {
            let file = variant.file.clone();
            let selected = active_variant.is_some_and(|v| v.file == file);
            let is_rec = rec_file == Some(variant.file.as_str());
            let on_select = on_select.clone();
            variant_list = variant_list.child(variant_row(
                id_prefix,
                index,
                variant,
                selected,
                is_rec,
                busy,
                &p,
                move |event, window, cx| on_select(file.clone(), event, window, cx),
            ));
        }
        container = container.child(variant_list);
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

    container = container.child(
        div().flex().justify_end().child(
            mumo_button(
                SharedString::from(format!("{id_prefix}-install")),
                ButtonVariant::Default,
                ButtonSize::Default,
                &p,
            )
            .disabled(busy || !platform_ok || active_variant.is_none())
            .child(icon(I::DownloadSimple, 15.))
            .child(ui_text!("settings.providers.local_models_subpage.add"))
            .on_click(on_start_download),
        ),
    );

    container.into_any_element()
}

/// Shared active download progress card with unified units and working cancel button.
pub(crate) fn render_download_progress(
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

pub(in crate::settings) fn installed_count(paths: &AppPaths) -> usize {
    managed_local::local_models_list(paths).map_or(0, |list| list.len())
}

impl SettingsView {
    pub(in crate::settings) fn open_local_models(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.local_models.is_none() {
            self.local_models = Some(LocalModelsState::new(&self.paths, window, cx));
        } else if let Some(state) = &mut self.local_models {
            state.reload(&self.paths);
        }
        self.local_models_open = true;
        if let Some(state) = &mut self.local_models
            && !state.is_busy()
        {
            state.navigate(LocalPage::Library);
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(in crate::settings) fn close_local_models(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .local_models
            .as_ref()
            .is_some_and(LocalModelsState::is_busy)
        {
            return;
        }
        if let Some(state) = &mut self.local_models {
            self.local_models_open = state.page != LocalPage::Library;
            state.navigate(LocalPage::Library);
            state.deleting = None;
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(in crate::settings) fn inspect_local_repo(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &mut self.local_models else {
            return;
        };
        if state.is_busy() {
            return;
        }
        let repo = state.repo_input.read(cx).value().trim().to_owned();
        self.inspect_local_id(repo, cx);
    }

    fn inspect_local_id(&mut self, repo: String, cx: &mut Context<Self>) {
        let Some(state) = &mut self.local_models else {
            return;
        };
        if state.is_busy() {
            return;
        }
        if repo.is_empty() {
            self.error(
                ui_text!("settings.providers.inspect_local_repo.input_required"),
                cx,
            );
            return;
        }
        state.inspecting = true;
        state.repository = None;
        state.selected_variant = None;
        state.variant_picker_open = false;
        if let Some(state) = &self.local_models {
            state.set_inputs_disabled(true, cx);
        }
        cx.notify();

        let runtime: TokioHandle = self.runtime.clone();
        let task = runtime.spawn(async move { managed_local::local_model_variants(repo).await });
        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                let mut reenable = false;
                if let Some(state) = &mut this.local_models {
                    state.inspecting = false;
                    reenable = !state.is_busy();
                    match result {
                        Ok(repository) => {
                            state.selected_variant = preferred_variant_file(&repository.variants);
                            state.variant_picker_open = false;
                            state.repository = Some(repository);
                        }
                        Err(err) => this.error(err, cx),
                    }
                }
                if reenable && let Some(state) = &this.local_models {
                    state.set_inputs_disabled(false, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::settings) fn start_local_download(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &mut self.local_models else {
            return;
        };
        if state.is_busy() {
            return;
        }
        let Some((repo_id, revision)) = state
            .repository
            .as_ref()
            .map(|r| (r.repo.clone(), r.revision.clone()))
        else {
            return;
        };
        let Some(file) = state.selected_variant.clone() else {
            return;
        };

        let id = Uuid::new_v4();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Progress>();
        state.variant_picker_open = false;
        state.downloading = Some(LocalDownloadProgress::new(id, file.clone()));
        if let Some(state) = &self.local_models {
            state.set_inputs_disabled(true, cx);
        }
        cx.notify();

        let paths = Arc::new(self.paths.clone());
        let file_name = file.clone();
        let task = self.runtime.spawn(async move {
            managed_local::local_model_install(&paths, id, repo_id, revision, file_name, tx).await
        });

        cx.spawn(async move |weak, cx| {
            while let Some(progress) = rx.recv().await {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(state) = &mut this.local_models
                        && let Some(active) = &mut state.downloading
                    {
                        active.apply(progress);
                        cx.notify();
                    }
                });
            }
            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                let paths = this.paths.clone();
                match result {
                    Ok(Some(installed)) => {
                        let model_ref = format!("mumo-local:{}", installed.id);
                        let label = local_model_label(&installed.file);
                        // Auto-assign translate role if unset so local LLM works immediately.
                        let should_assign_translate = this
                            .store
                            .snapshot()
                            .extra
                            .get("roleModels")
                            .and_then(|roles| roles.get("translate"))
                            .and_then(Value::as_str)
                            .is_none_or(str::is_empty);
                        let assignment = if should_assign_translate {
                            this.store.patch(|settings| {
                                let entry = settings
                                    .extra
                                    .entry("roleModels".to_owned())
                                    .or_insert_with(|| json!({}));
                                if let Some(map) = entry.as_object_mut() {
                                    map.insert(
                                        "translate".into(),
                                        Value::String(model_ref.clone()),
                                    );
                                }
                            })
                        } else {
                            Ok(())
                        };
                        if let Some(state) = &mut this.local_models {
                            state.downloading = None;
                            state.repository = None;
                            state.selected_variant = None;
                            state.variant_picker_open = false;
                            state.reload(&paths);
                        }
                        if let Some(state) = &this.local_models {
                            state.set_inputs_disabled(state.is_busy(), cx);
                        }
                        match assignment {
                            Ok(()) => this.status(
                                ui_fmt!("settings.providers.start_local_download.add_done", label = label),
                                cx,
                            ),
                            Err(error) => this.error(
                                ui_fmt!("settings.navigation.change.settings_save_error", error = error),
                                cx,
                            ),
                        }
                        cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                        cx.emit(SettingsEvent::Changed(SettingsChange::Models));
                    }
                    Ok(None) => {
                        if let Some(state) = &mut this.local_models {
                            state.downloading = None;
                        }
                        if let Some(state) = &this.local_models {
                            state.set_inputs_disabled(state.is_busy(), cx);
                        }
                        this.status(ui_text!("settings.providers.start_local_download.done"), cx);
                    }
                    Err(err) => {
                        if let Some(state) = &mut this.local_models {
                            state.downloading = None;
                        }
                        if let Some(state) = &this.local_models {
                            state.set_inputs_disabled(state.is_busy(), cx);
                        }
                        this.error(err, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::settings) fn cancel_local_download(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = &self.local_models
            && let Some(active) = &state.downloading
        {
            let _ = managed_local::local_model_cancel(active.id);
        }
        cx.notify();
    }

    pub(in crate::settings) fn remove_local_model(&mut self, id: String, cx: &mut Context<Self>) {
        let paths = Arc::new(self.paths.clone());
        let remove_id = id.clone();
        let task = self
            .runtime
            .spawn(async move { managed_local::local_model_remove(&paths, remove_id).await });
        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                let paths = this.paths.clone();
                if let Some(state) = &mut this.local_models {
                    state.deleting = None;
                    state.reload(&paths);
                }
                match result {
                    Ok(()) => {
                        this.status(
                            ui_text!("settings.providers.remove_local_model.model_delete_done"),
                            cx,
                        );
                        cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                        cx.emit(SettingsEvent::Changed(SettingsChange::Models));
                    }
                    Err(err) => this.error(err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::settings) fn toggle_local_translation_only(
        &mut self,
        id: String,
        translation_only: bool,
        cx: &mut Context<Self>,
    ) {
        self.change(
            SettingsChange::Providers,
            move |settings| {
                let mut current: Vec<String> = settings
                    .extra
                    .get("localTranslationOnlyModelIds")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                current.retain(|entry| entry != &id);
                if translation_only {
                    current.push(id);
                }
                settings
                    .extra
                    .insert("localTranslationOnlyModelIds".into(), json!(current));
            },
            cx,
        );
    }

    pub(in crate::settings) fn local_models_subpage(
        &mut self,
        settings: &SettingsFile,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let Some(state) = &self.local_models else {
            return div().into_any_element();
        };

        let busy = state.is_busy();
        let scroll = state.scroll.clone();
        let installed = &state.installed;

        let hover = hover_bg(&p);
        let mut sections: Vec<AnyElement> = Vec::new();

        let recommended = ui_text!("settings.providers.local_models_subpage.recommended_title");
        let hugging_face = ui_text!("settings.providers.local_models_subpage.hugging_face");
        let title = match state.page {
            LocalPage::Library => ui_text!("settings.providers.local_llm"),
            LocalPage::Recommended => recommended,
            LocalPage::HuggingFace => hugging_face,
        };
        if state.page == LocalPage::Library {
            let mut options = group_surface(&p);
            for (index, (page, label, description)) in [
                (
                    LocalPage::Recommended,
                    ui_text!("settings.providers.local_models_subpage.browse"),
                    ui_text!("settings.providers.local_models_subpage.recommended_desc"),
                ),
                (
                    LocalPage::HuggingFace,
                    hugging_face,
                    ui_text!("settings.providers.local_models_subpage.gguf_add"),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                options = options.child(
                    group_row(&p, index > 0)
                        .id(("local-category", index))
                        .when(index == 0, |row| row.rounded_t(px(SETTINGS_CARD_RADIUS)))
                        .when(page == LocalPage::HuggingFace, |row| {
                            row.rounded_b(px(SETTINGS_CARD_RADIUS))
                        })
                        .cursor_pointer()
                        .hover(move |row| row.bg(hover))
                        .child(row_copy(label, Some(description), &p))
                        .child(icon(I::CaretRight, 16.))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(st) = &mut this.local_models
                                && !st.is_busy()
                            {
                                st.navigate(page);
                                if page == LocalPage::HuggingFace {
                                    st.repo_input.focus_handle(cx).focus(window, cx);
                                }
                                cx.notify();
                            }
                        })),
                );
            }
            sections.push(
                settings_group(
                    section_heading().child(ui_text!(
                        "settings.providers.local_models_subpage.model_add"
                    )),
                    options,
                )
                .into_any_element(),
            );
        }
        if state.page == LocalPage::Recommended {
            let mut rec_card = group_surface(&p);
            for (index, item) in RECOMMENDED_LOCAL_MODELS.iter().enumerate() {
                let is_installed = installed
                    .iter()
                    .any(|m| m.repo.eq_ignore_ascii_case(item.repo));
                let repo_id = item.repo;

                let tag = if item.translation_only {
                    ui_text!("settings.providers.local_models_subpage.recommended_tag_translate")
                } else {
                    ui_text!("settings.providers.local_models_subpage.recommended_tag_chat")
                };
                rec_card = rec_card.child(
                    div()
                        .id(("local-rec", index))
                        .when(index == 0, |row| row.rounded_t(px(SETTINGS_CARD_RADIUS)))
                        .when(index + 1 == RECOMMENDED_LOCAL_MODELS.len(), |row| {
                            row.rounded_b(px(SETTINGS_CARD_RADIUS))
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .px(px(16.))
                        .py(px(12.))
                        .when(index > 0, |row| {
                            row.border_t_1().border_color(rgb(p.border.rgb()))
                        })
                        .when(!busy, |row| {
                            row.cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.inspect_local_id(repo_id.to_owned(), cx);
                                }))
                        })
                        .when(busy, |row| row.opacity(0.6))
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
            sections.push(rec_card.into_any_element());
        }
        if state.page != LocalPage::Library {
            let mut add_body = div().flex().flex_col().gap(px(12.)).p(px(16.));
            if state.page == LocalPage::HuggingFace {
                add_body = add_body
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
                                    input_shell(&p, Input::new(&state.repo_input))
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
                                .child(if state.inspecting {
                                    ui_text!("settings.providers.local_models_subpage.label")
                                } else {
                                    ui_text!("settings.providers.local_models_subpage.model")
                                })
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.inspect_local_repo(cx)),
                                ),
                            ),
                    );
            } else if state.inspecting {
                add_body =
                    add_body.child(ui_text!("settings.providers.local_models_subpage.label"));
            }
            if let Some(repo) = &state.repository {
                let weak_select = cx.entity().downgrade();
                let weak_terms = cx.entity().downgrade();
                add_body = add_body.child(render_repository_picker(
                    "local",
                    &self.paths,
                    repo,
                    state.selected_variant.as_deref(),
                    state.variant_picker_open,
                    busy,
                    &p,
                    LocalPickerCallbacks {
                        on_toggle_picker: Box::new(cx.listener(|this, _, _, cx| {
                            if let Some(st) = &mut this.local_models
                                && !st.is_busy()
                            {
                                st.variant_picker_open = !st.variant_picker_open;
                                cx.notify();
                            }
                        })),
                        on_select_variant: Box::new(move |file, _, _, cx| {
                            let _ = weak_select.update(cx, |this, cx| {
                                if let Some(st) = &mut this.local_models
                                    && !st.is_busy()
                                {
                                    st.selected_variant = Some(file);
                                    cx.notify();
                                }
                            });
                        }),
                        on_start_download: Box::new(cx.listener(|this, _, _, cx| {
                            this.start_local_download(cx);
                        })),
                        on_open_terms_error: Box::new(move |msg, _, cx| {
                            let _ = weak_terms.update(cx, |this, cx| {
                                this.error(msg, cx);
                            });
                        }),
                    },
                ));
            }

            if let Some(active) = &state.downloading {
                add_body = add_body.child(render_download_progress(
                    "local",
                    active,
                    &p,
                    cx.listener(|this, _, _, cx| this.cancel_local_download(cx)),
                ));
            }

            if state.page == LocalPage::HuggingFace
                || state.inspecting
                || state.repository.is_some()
                || state.downloading.is_some()
            {
                sections.push(group_surface(&p).child(add_body).into_any_element());
            }
        } else {
            let list_heading = section_heading().child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(ui_text!(
                                "settings.providers.local_models_subpage.add_model"
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(SharedString::from(ui_fmt!(
                                "settings.providers.model_count",
                                installed.len()
                            ))),
                    ),
            );
            let mut list_card = group_surface(&p);

            if installed.is_empty() {
                list_card = list_card.child(empty_note(
                    ui_text!("settings.providers.local_models_subpage.add_model_2"),
                    &p,
                ));
            } else {
                let local_trans_only: Vec<String> = settings
                    .extra
                    .get("localTranslationOnlyModelIds")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();

                for (index, model) in installed.iter().enumerate() {
                    let fixed_trans_only = model.profile.translation_only();
                    let is_trans_only =
                        fixed_trans_only || local_trans_only.iter().any(|x| x == &model.id);
                    let label = local_model_label(&model.file);
                    let desc = format!("{} · {}", model.repo, format_size(model.size));
                    let del_id = model.id.clone();
                    let del_label = label.clone();
                    let toggle_id = model.id.clone();

                    list_card = list_card.child(
                        group_row(&p, index > 0)
                            .child(row_copy(label, Some(&desc), &p))
                            .when(!fixed_trans_only, |row| {
                                row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.muted_foreground.rgb()))
                                            .child(ui_text!("common.translation_only")),
                                    )
                                    .child(
                                        mumo_switch(
                                            SharedString::from(format!("local-to-{index}")),
                                            is_trans_only,
                                            &p,
                                            self.scheme,
                                        )
                                        .disabled(busy)
                                        .accessibility_label(ui_text!(
                                            "settings.providers.local_models_subpage.translation"
                                        ))
                                        .on_toggle(
                                            cx.listener(move |this, &checked, _, cx| {
                                                this.toggle_local_translation_only(
                                                    toggle_id.clone(),
                                                    checked,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    ),
                            )
                            })
                            .child(crate::components::with_tooltip(
                                mumo_button(
                                    SharedString::from(format!("local-del-{index}")),
                                    ButtonVariant::Destructive,
                                    ButtonSize::Icon,
                                    &p,
                                )
                                .accessibility_label(ui_text!("common.delete"))
                                .child(icon(I::Trash, 16.))
                                .disabled(busy)
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if let Some(st) = &mut this.local_models {
                                            st.deleting = Some((del_id.clone(), del_label.clone()));
                                            cx.notify();
                                        }
                                    },
                                )),
                                SharedString::from(format!("local-del-tip-{index}")),
                                ui_text!("common.delete"),
                                &p,
                            )),
                    );
                }
            }
            sections.push(settings_group(list_heading, list_card).into_any_element());
        }
        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(back_button(
                "local-back",
                busy,
                &p,
                cx.listener(|this, _, window, cx| this.close_local_models(window, cx)),
            ))
            .child(
                div()
                    .w(px(32.))
                    .h(px(32.))
                    .rounded(px(10.))
                    .bg(rgb(p.muted.rgb()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(I::HardDrives, 17.)),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .into_any_element();

        settings_subpage("local-models-subpage", header, &scroll, sections, None).into_any_element()
    }

    pub(in crate::settings) fn local_model_confirmation(
        &self,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.local_models.as_ref()?;
        let (del_id, del_name) = state.deleting.clone()?;
        let busy = state.is_busy();
        let p = self.palette;
        let scheme = self.scheme;
        Some(confirm_delete_dialog(
            "local-delete-confirm",
            true,
            ui_text!("settings.providers.local_model_confirmation.model_delete"),
            ui_fmt!(
                "settings.providers.local_model_confirmation.delete",
                del_name = del_name
            ),
            ui_text!("common.delete"),
            busy,
            &p,
            scheme,
            cx.listener(|this, _, _, cx| {
                if let Some(st) = &mut this.local_models {
                    st.deleting = None;
                    cx.notify();
                }
            }),
            cx.listener(move |this, _, _, cx| {
                this.remove_local_model(del_id.clone(), cx);
            }),
        ))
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
    div()
        .id((SharedString::from(format!("{id_prefix}-variant")), index))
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
        .when(!disabled, |row| {
            row.cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(on_click)
        })
        .when(disabled, |row| row.opacity(0.55))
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
mod tests {
    use super::*;

    fn variant(file: &str, size: u64) -> Variant {
        Variant {
            file: file.to_owned(),
            size,
            sha256: "a".repeat(64),
        }
    }

    #[test]
    fn preferred_variant_selects_q4_k_m_over_smaller_variants() {
        let variants = vec![
            variant("plamo-3-translate-0.8b-Q2_K.gguf", 350 * 1024 * 1024),
            variant("plamo-3-translate-0.8b-Q4_K_M.gguf", 573 * 1024 * 1024),
            variant("plamo-3-translate-0.8b-Q8_0.gguf", 850 * 1024 * 1024),
        ];
        assert_eq!(
            preferred_variant_file(&variants).as_deref(),
            Some("plamo-3-translate-0.8b-Q4_K_M.gguf")
        );
        assert!(should_show_quantization_picker(&variants));
    }

    #[test]
    fn single_candidate_hides_quantization_picker() {
        let single = vec![variant("model-Q4_K_M.gguf", 573 * 1024 * 1024)];
        assert!(!should_show_quantization_picker(&single));
        assert_eq!(
            preferred_variant_file(&single).as_deref(),
            Some("model-Q4_K_M.gguf")
        );

        let empty: Vec<Variant> = Vec::new();
        assert!(!should_show_quantization_picker(&empty));
        assert_eq!(preferred_variant_file(&empty), None);
    }

    #[test]
    fn primary_recommended_model_is_plamo_0_8b_with_readme_ja() {
        let primary = &RECOMMENDED_LOCAL_MODELS[0];
        assert_eq!(primary.repo, PRIMARY_LOCAL_MODEL_REPO);
        assert_eq!(primary.title, "PLaMo 3 Translate 0.8B");
        assert!(primary.translation_only);
        assert_eq!(primary.terms_url, PLAMO_0_8B_TERMS_URL);
    }

    #[test]
    fn download_total_summary_does_not_claim_runtime_installed_when_unavailable() {
        let unsupported = managed_local::DownloadSizeEstimate {
            model_bytes: 573_000_000,
            runtime_bytes: 0,
            total_bytes: 573_000_000,
            runtime_installed: false,
        };
        let summary = download_total_summary_for_estimate(unsupported);
        assert_eq!(summary, "573 MB");
        assert!(!summary.contains("インストール済み"));
        assert!(!summary.contains("already installed"));

        let installed = managed_local::DownloadSizeEstimate {
            model_bytes: 573_000_000,
            runtime_bytes: 0,
            total_bytes: 573_000_000,
            runtime_installed: true,
        };
        let installed_summary = download_total_summary_for_estimate(installed);
        assert!(installed_summary.contains("573 MB"));
    }
}
