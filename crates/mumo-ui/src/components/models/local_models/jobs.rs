use gpui_kit::{Context, ScrollHandle, Window};
use mumo_core::{
    byok::managed_local::{self, InstalledModel},
    paths::AppPaths,
};
use tokio::runtime::Handle as TokioHandle;
use uuid::Uuid;

use crate::turn_config::local_model_label;

use super::{
    LocalDownloadProgress, LocalModelsState, LocalPage, installed_repo, preferred_variant_file,
};

pub(super) fn validate_search(installed: &[InstalledModel], source: &str) -> Result<(), String> {
    if source.trim().is_empty() {
        return Err(ui_text!("settings.providers.local_models.input_required").to_owned());
    }
    if let Some(repo) = managed_local::source_repository_id(source)
        && installed_repo(installed, &repo)
    {
        return Err(ui_text!("settings.providers.local_models.already_installed").to_owned());
    }
    Ok(())
}

/// Host-specific actions; browsing and download presentation are identical in both views.
pub(crate) trait LocalModelHost: Sized + 'static {
    const QUEUE_ONLY: bool = false;

    fn planned_file(&self, _repo: &str) -> Option<String> {
        None
    }

    fn confirm_local_variant(&mut self, cx: &mut Context<Self>) {
        self.start_download(cx);
    }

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
        if let Err(error) = validate_search(&state.installed, &repo) {
            self.local_error(error, cx);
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
                let planned = result
                    .as_ref()
                    .ok()
                    .and_then(|repo| this.planned_file(&repo.repo));
                let Some(state) = this.local_state() else {
                    return;
                };
                state.inspecting = false;
                match result {
                    Ok(repository) => {
                        state.selected_variant = planned
                            .filter(|file| repository.variants.iter().any(|v| v.file == *file))
                            .or_else(|| preferred_variant_file(&repository.variants));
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

pub(super) fn download_feedback(
    result: Result<Option<InstalledModel>, String>,
    assign: impl FnOnce(&str) -> std::io::Result<()>,
) -> Result<String, String> {
    let Some(model) = result? else {
        return Ok(ui_text!("settings.providers.local_models.download_cancelled").to_owned());
    };
    let label = local_model_label(&model.file);
    assign(&model.id).map_err(|error| {
        ui_fmt!(
            "settings.providers.local_models.assignment_failed",
            label = label,
            error = error
        )
    })?;
    Ok(ui_fmt!(
        "settings.providers.local_models.added",
        label = label
    ))
}
