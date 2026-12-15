//! Snapshot configuration and preflight before starting capture.

use gpui_kit::Context;
use gpui_kit::Window;
use mumo_core::storage::config::{LanguagePair, ModelRole};

use crate::{settings::SettingsSection, turn_config};

use super::super::Workspace;

impl Workspace {
    pub(in crate::workspace) fn sync_snapshot(&self) {
        let Some(snapshot) = self.services.snapshot.clone() else {
            return;
        };
        let active = turn_config::snapshot_model(&self.settings, &self.models);
        let config = turn_config::snapshot_config(&self.settings, &self.models, active);
        self.services.runtime.spawn(async move {
            let _ = mumo_core::snapshot::snapshot_sync_config(snapshot, config).await;
        });
    }

    /// Checks OCR + translation model readiness BEFORE entering region selection,
    /// notifying the user of only the missing item(s) and guiding directly to the right settings page.
    pub(in crate::workspace) fn start_snapshot(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.services.snapshot.clone() else {
            return;
        };
        let has_model = turn_config::snapshot_model(&self.settings, &self.models).is_some();
        let ocr_task = self.services.runtime.spawn(async move {
            mumo_core::snapshot::models::snapshot_ocr_status(&snapshot).await
        });
        let snapshot_for_start = self.services.snapshot.clone();
        let runtime = self.services.runtime.clone();
        cx.spawn_in(window, async move |weak, cx| {
            let ocr_installed = ocr_task
                .await
                .ok()
                .and_then(Result::ok)
                .is_some_and(|status| status.base_installed);
            match evaluate_snapshot_preflight(ocr_installed, has_model) {
                SnapshotPreflight::Ready => {
                    if let Some(snapshot) = snapshot_for_start {
                        let start_task =
                            runtime.spawn(mumo_core::snapshot::snapshot_start(snapshot));
                        if let Ok(Err(error)) = start_task.await {
                            let _ = weak.update_in(cx, |this, _, cx| this.show_error(error, cx));
                        }
                    }
                }
                SnapshotPreflight::MissingOcr => {
                    let _ = weak.update_in(cx, |this, window, cx| {
                        this.show_error(
                            ui_text!("workspace.window.snapshot_preflight.missing_ocr"),
                            cx,
                        );
                        this.open_settings(SettingsSection::Snapshot, window, cx);
                    });
                }
                SnapshotPreflight::MissingTranslationModel => {
                    let _ = weak.update_in(cx, |this, window, cx| {
                        this.show_error(
                            ui_text!("workspace.window.snapshot_preflight.missing_model"),
                            cx,
                        );
                        this.open_settings(SettingsSection::Models, window, cx);
                    });
                }
                SnapshotPreflight::MissingBoth => {
                    let _ = weak.update_in(cx, |this, window, cx| {
                        this.show_error(
                            ui_text!("workspace.window.snapshot_preflight.missing_both"),
                            cx,
                        );
                        this.open_settings(SettingsSection::Snapshot, window, cx);
                    });
                }
            }
        })
        .detach();
    }

    pub fn set_snapshot_model(&mut self, reference: &str, cx: &mut Context<Self>) {
        self.patch_settings(|settings| {
            settings.set_role_pin(ModelRole::Snapshot, Some(reference.to_owned()));
        });
        self.sync_snapshot();
        cx.notify();
    }

    /// Applies a language pair picked in the capture HUD to translate mode.
    pub fn set_snapshot_languages(&mut self, source: &str, target: &str, cx: &mut Context<Self>) {
        self.patch_settings(|settings| {
            settings.set_snapshot_languages(LanguagePair { source, target });
        });
        self.sync_snapshot();
        self.needs_composer_refresh = true;
        cx.notify();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SnapshotPreflight {
    Ready,
    MissingOcr,
    MissingTranslationModel,
    MissingBoth,
}

/// Evaluates Snapshot readiness before entering region selection so missing prerequisites
/// are reported upfront instead of after dragging a region.
pub(super) fn evaluate_snapshot_preflight(
    ocr_base_installed: bool,
    has_translation_model: bool,
) -> SnapshotPreflight {
    match (ocr_base_installed, has_translation_model) {
        (true, true) => SnapshotPreflight::Ready,
        (false, true) => SnapshotPreflight::MissingOcr,
        (true, false) => SnapshotPreflight::MissingTranslationModel,
        (false, false) => SnapshotPreflight::MissingBoth,
    }
}
