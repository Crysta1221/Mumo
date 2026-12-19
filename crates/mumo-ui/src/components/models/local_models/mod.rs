mod catalog;
mod dialog;
mod jobs;

pub(crate) use catalog::RECOMMENDED_LOCAL_MODELS;
pub(crate) use jobs::LocalModelHost;

use crate::components::input::InputLabelExt as _;
use std::sync::Arc;

use gpui_kit::{
    App, AppContext as _, Context, Entity, ScrollHandle, Window,
    base::input::{InputEvent, InputState},
    px,
};
use mumo_core::{
    byok::managed_local::{
        self, InstalledModel, Progress, Repository, Variant, default_selected_variant,
    },
    paths::AppPaths,
};
use uuid::Uuid;

fn read_installed(paths: &AppPaths) -> Result<Vec<InstalledModel>, String> {
    managed_local::local_models_list(paths)
        .map_err(|error| ui_fmt!("settings.providers.local_models.list_error", error = error))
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
    pub(crate) installed: Arc<[InstalledModel]>,
    pub(crate) repository: Option<Repository>,
    pub(crate) selected_variant: Option<String>,
    pub(crate) variant_picker_open: bool,
    pub(crate) inspecting: bool,
    pub(crate) downloading: Option<LocalDownloadProgress>,
    pub(crate) removing: bool,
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
        Ok(Self::from_installed(
            read_installed(paths)?.into(),
            window,
            cx,
        ))
    }

    pub(crate) fn from_installed<T: LocalModelHost>(
        installed: Arc<[InstalledModel]>,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Self {
        let repo_input = cx.new(|cx| {
            InputState::new(window, cx)
                .input_label(ui_text!("settings.providers.local_models.repository_id"))
                .placeholder(ui_text!(
                    "settings.providers.local_models.repository_placeholder"
                ))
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
        Self {
            page: LocalPage::Library,
            repo_input,
            installed,
            repository: None,
            selected_variant: None,
            variant_picker_open: false,
            inspecting: false,
            downloading: None,
            removing: false,
            deleting: None,
            scroll: ScrollHandle::new(),
            picker_scroll: ScrollHandle::new(),
            variants_scroll: ScrollHandle::new(),
        }
    }

    pub(crate) fn reload(&mut self, paths: &AppPaths) -> Result<(), String> {
        self.installed = read_installed(paths)?.into();
        Ok(())
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.removing || self.inspecting || self.downloading.is_some()
    }

    pub(crate) fn set_inputs_disabled(&self, disabled: bool, cx: &mut App) {
        self.repo_input
            .update(cx, |input, cx| input.set_disabled(disabled, cx));
    }
}

/// Returns the default preselected variant filename (`Q4_K_M` when present, otherwise first candidate).
/// Note: Use `managed_local::recommended_variant` / `is_recommended_variant` when deciding whether
/// to display a "推奨" (Recommended) badge so repositories without `Q4_K_M` are never falsely marked.
pub(crate) fn preferred_variant_file(variants: &[Variant]) -> Option<String> {
    default_selected_variant(variants).map(|v| v.file.clone())
}

impl LocalPage {
    pub(crate) fn title(self, library_title: &'static str) -> &'static str {
        match self {
            Self::Library => library_title,
            Self::Recommended => {
                ui_text!("settings.providers.local_models.recommended_title")
            }
            Self::HuggingFace => ui_text!("settings.providers.local_models.hugging_face"),
        }
    }
}

#[cfg(test)]
mod tests;
