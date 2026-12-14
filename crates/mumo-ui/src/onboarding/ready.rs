mod dialog;
mod view;

use crate::snapshot_download::DownloadPhase;
use crate::turn_config::roles::{Role, role_allows, role_pin};
use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, SharedString, Styled, div,
    prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{
    snapshot::models,
    theme::{DEFAULT_THEME_ID, PRESETS},
};
use serde_json::{Value, json};

use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon, icon_weighted},
    components::{
        ButtonSize, ButtonVariant, DialogSize, mumo_button, mumo_dialog, mumo_icon_button,
        mumo_switch,
    },
    motion::rgba_alpha,
    settings::{
        SettingsChange,
        parts::{group_row, group_surface, row_copy},
    },
    turn_config::load_models,
};

use super::{OnboardingView, Step};

pub(super) struct SnapshotDownloadDialog {
    pub(super) pack_id: &'static str,
    pub(super) title: String,
    pub(super) phase: DownloadPhase,
}

impl OnboardingView {
    pub(super) fn load_ocr_status(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let task = self
            .runtime
            .spawn(async move { models::snapshot_ocr_status(&snapshot).await });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(status)) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.ocr = Some(status);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn is_snapshot_download_active(&self) -> bool {
        self.snapshot_dialog
            .as_ref()
            .is_some_and(|d| matches!(d.phase, DownloadPhase::Active { .. }))
    }

    pub(super) fn open_snapshot_download(&mut self, pack_id: &'static str, cx: &mut Context<Self>) {
        if self.is_snapshot_download_active() {
            return;
        }
        let title = if pack_id == models::INPAINT_PACK_ID {
            ui_text!("settings.snapshot.dialog.title_inpaint_required").to_owned()
        } else {
            ui_text!("settings.snapshot.dialog.title_base_required").to_owned()
        };
        self.snapshot_dialog = Some(SnapshotDownloadDialog {
            pack_id,
            title,
            phase: DownloadPhase::Confirm,
        });
        cx.notify();
    }

    fn begin_snapshot_download(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let Some(dialog) = self.snapshot_dialog.as_mut() else {
            return;
        };
        let pack_id = dialog.pack_id;

        dialog.phase.start(
            snapshot,
            pack_id,
            &self.runtime,
            |this| this.snapshot_dialog.as_mut().map(|d| &mut d.phase),
            move |this, result, cx| match result {
                Ok(Some(status)) => {
                    this.ocr = Some(status);
                    let key = if pack_id == models::INPAINT_PACK_ID {
                        "snapshotInpaintEnabled"
                    } else {
                        "snapshotEnabled"
                    };
                    if !this.patch_settings(
                        SettingsChange::Snapshot,
                        |s| {
                            s.extra.insert(key.into(), json!(true));
                        },
                        cx,
                    ) {
                        this.snapshot_dialog = None;
                        cx.notify();
                        return;
                    }
                    if let Some(dialog) = &mut this.snapshot_dialog {
                        dialog.phase = DownloadPhase::Complete;
                    }
                }
                Ok(None) => {
                    this.snapshot_dialog = None;
                    this.load_ocr_status(cx);
                }
                Err(err) => {
                    if let Some(dialog) = &mut this.snapshot_dialog {
                        dialog.phase = DownloadPhase::Error(err);
                    }
                }
            },
            cx,
        );
    }

    fn cancel_snapshot_download(&mut self, cx: &mut Context<Self>) {
        if self
            .snapshot_dialog
            .as_mut()
            .is_some_and(|dialog| dialog.phase.cancel())
        {
            cx.notify();
        }
    }
}
