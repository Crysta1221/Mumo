use super::*;
use crate::components::snapshot_download::{DialogActions, DialogView, render_dialog};
impl SettingsView {
    pub(in crate::settings) fn snapshot_dialog(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let scheme = self.scheme;

        if let Some(target) = &self.snapshot_ui.deleting {
            let settings = self.store.snapshot();
            let snapshot_enabled = flag(&settings, "snapshotEnabled");
            let inpaint_enabled = flag(&settings, "snapshotInpaintEnabled");
            let pack_id = target.pack_id;
            let label = target.label.clone();
            let title = if pack_id == models::INPAINT_PACK_ID {
                ui_text!("settings.snapshot.ocr_row.confirm_remove_inpaint")
            } else {
                ui_text!("settings.snapshot.ocr_row.confirm_remove")
            };
            let description = if pack_id == "base" && snapshot_enabled {
                ui_fmt!(
                    "settings.snapshot.ocr_row.confirm_remove_base_active",
                    label = label
                )
            } else if pack_id == models::INPAINT_PACK_ID && inpaint_enabled {
                ui_fmt!(
                    "settings.snapshot.ocr_row.confirm_remove_inpaint_active",
                    label = label
                )
            } else {
                ui_fmt!(
                    "settings.snapshot.ocr_row.confirm_remove_desc",
                    label = label
                )
            };
            let busy = self.snapshot_ui.removing;
            return Some(confirm_delete_dialog(
                "snapshot-model-delete-confirm",
                true,
                title,
                description,
                ui_text!("common.delete"),
                busy,
                &p,
                scheme,
                cx.listener(|this, _, _, cx| {
                    if !this.snapshot_ui.removing {
                        this.snapshot_ui.deleting = None;
                        cx.notify();
                    }
                }),
                cx.listener(move |this, _, _, cx| {
                    this.remove_ocr(pack_id, label.clone(), cx);
                }),
            ));
        }

        let dialog = self.snapshot_ui.dialog.as_ref()?;
        Some(render_dialog::<Self>(
            DialogView {
                id: "snapshot-ocr-dialog",
                pack_id: dialog.pack_id,
                title: &dialog.title,
                phase: &dialog.phase,
            },
            DialogActions {
                close: |this, cx| {
                    this.close_snapshot_download_dialog();
                    cx.notify();
                },
                start: Self::begin_dialog_download,
                cancel: Self::cancel_dialog_download,
                error: |this, error, cx| this.error(error, cx),
            },
            &p,
            scheme,
            cx,
        ))
    }
}
