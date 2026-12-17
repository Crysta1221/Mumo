mod dialog;
mod view;

use crate::components::snapshot_download::DownloadPhase;
use crate::settings::{SettingsChange, SettingsSection, SettingsView, flag, format_bytes, parts};
use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, flag_image, icon, icon_weighted, spinning_svg},
    components::{
        ButtonSize, ButtonVariant, dialog::confirm_delete_dialog, mumo_button, mumo_switch,
    },
    motion::rgba_alpha,
};
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, IntoElement, ParentElement, Styled, div, img,
    prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{snapshot::models, storage::SettingsFile};

const RAPID_OCR_LICENSE_URL: &str = "https://github.com/RapidAI/RapidOCR";
const LAMA_LICENSE_URL: &str = "https://github.com/advimman/lama";

#[derive(Default)]
pub(in crate::settings) struct SnapshotUiState {
    dialog: Option<DownloadDialog>,
    deleting: Option<DeleteTarget>,
    removing: bool,
    pending_enable_base: bool,
    pending_enable_inpaint: bool,
}

impl SnapshotUiState {
    fn is_download_active(&self) -> bool {
        self.dialog
            .as_ref()
            .is_some_and(|d| matches!(d.phase, DownloadPhase::Active { .. }))
    }

    fn is_locked(&self) -> bool {
        self.is_download_active() || self.removing
    }
}

struct DeleteTarget {
    pack_id: &'static str,
    label: String,
}

struct DownloadDialog {
    pack_id: &'static str,
    title: String,
    auto_enable: bool,
    started_from_toggle: bool,
    phase: DownloadPhase,
}

impl SettingsView {
    pub(in crate::settings) fn load_ocr_status(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let task = self
            .runtime
            .spawn(async move { models::snapshot_ocr_status(&snapshot).await });
        cx.spawn(async move |this, cx| {
            let result = task.await.unwrap_or_else(|error| Err(error.to_string()));
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(status) => this.ocr = Some(status),
                    Err(error) => this.error(error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::settings) fn dismiss_snapshot_dialog(&mut self) -> bool {
        if self.snapshot_ui.deleting.is_some() {
            if !self.snapshot_ui.removing {
                self.snapshot_ui.deleting = None;
            }
            return true;
        }
        if self.snapshot_ui.dialog.is_some() {
            if !self.snapshot_ui.is_download_active() {
                self.close_snapshot_download_dialog();
            }
            return true;
        }
        false
    }

    fn close_snapshot_download_dialog(&mut self) {
        if self.snapshot_ui.is_download_active() {
            return;
        }
        self.snapshot_ui.dialog = None;
        self.snapshot_ui.pending_enable_base = false;
        self.snapshot_ui.pending_enable_inpaint = false;
    }

    fn open_confirm_download_dialog(
        &mut self,
        pack_id: &'static str,
        auto_enable: bool,
        cx: &mut Context<Self>,
    ) {
        let title = if pack_id == models::INPAINT_PACK_ID {
            ui_text!("settings.snapshot.dialog.title_inpaint_required").to_owned()
        } else {
            ui_text!("settings.snapshot.dialog.title_base_required").to_owned()
        };
        if auto_enable {
            if pack_id == models::INPAINT_PACK_ID {
                self.snapshot_ui.pending_enable_inpaint = true;
            } else {
                self.snapshot_ui.pending_enable_base = true;
            }
        }
        self.snapshot_ui.dialog = Some(DownloadDialog {
            pack_id,
            title,
            auto_enable,
            started_from_toggle: auto_enable,
            phase: DownloadPhase::Confirm,
        });
        cx.notify();
    }

    fn start_direct_download(
        &mut self,
        pack_id: &'static str,
        label: String,
        cx: &mut Context<Self>,
    ) {
        if !cfg!(windows) || self.snapshot.is_none() || self.snapshot_ui.is_locked() {
            return;
        }
        self.snapshot_ui.dialog = Some(DownloadDialog {
            pack_id,
            title: ui_fmt!("settings.snapshot.dialog.title_download", label = label),
            auto_enable: false,
            started_from_toggle: false,
            phase: DownloadPhase::Confirm,
        });
        self.begin_dialog_download(cx);
    }

    fn begin_dialog_download(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let Some(dialog) = self.snapshot_ui.dialog.as_mut() else {
            return;
        };
        if matches!(dialog.phase, DownloadPhase::Active { .. }) {
            return;
        }
        let pack_id = dialog.pack_id;

        if dialog.started_from_toggle {
            dialog.auto_enable = true;
            if pack_id == models::INPAINT_PACK_ID {
                self.snapshot_ui.pending_enable_inpaint = true;
            } else if pack_id == "base" {
                self.snapshot_ui.pending_enable_base = true;
            }
        }
        dialog.phase.start(
            snapshot,
            pack_id,
            &self.runtime,
            |this| this.snapshot_ui.dialog.as_mut().map(|d| &mut d.phase),
            move |this, result, cx| {
                match result {
                    Ok(Some(status)) => {
                        this.ocr = Some(status);
                        let (completed_pack, auto_enable) = this
                            .snapshot_ui
                            .dialog
                            .as_ref()
                            .map_or(("", false), |d| (d.pack_id, d.auto_enable));
                        if auto_enable {
                            if completed_pack == "base" {
                                this.snapshot_ui.pending_enable_base = false;
                                this.set_extra(
                                    SettingsChange::Snapshot,
                                    "snapshotEnabled",
                                    true,
                                    cx,
                                );
                            } else if completed_pack == models::INPAINT_PACK_ID {
                                this.snapshot_ui.pending_enable_inpaint = false;
                                this.set_extra(
                                    SettingsChange::Snapshot,
                                    "snapshotInpaintEnabled",
                                    true,
                                    cx,
                                );
                            }
                        }
                        if let Some(dialog) = &mut this.snapshot_ui.dialog {
                            dialog.auto_enable = false;
                            dialog.phase = DownloadPhase::Complete;
                        }
                    }
                    Ok(None) => {
                        // Cancelled cleanly.
                        this.snapshot_ui.pending_enable_base = false;
                        this.snapshot_ui.pending_enable_inpaint = false;
                        this.snapshot_ui.dialog = None;
                        this.load_ocr_status(cx);
                    }
                    Err(error) => {
                        this.snapshot_ui.pending_enable_base = false;
                        this.snapshot_ui.pending_enable_inpaint = false;
                        this.error(error.clone(), cx);
                        if let Some(dialog) = &mut this.snapshot_ui.dialog {
                            dialog.auto_enable = false;
                            dialog.phase = DownloadPhase::Error(error);
                        }
                    }
                }
            },
            cx,
        );
    }

    fn cancel_dialog_download(&mut self, cx: &mut Context<Self>) {
        if self
            .snapshot_ui
            .dialog
            .as_mut()
            .is_some_and(|dialog| dialog.phase.cancel())
        {
            cx.notify();
        }
    }

    fn remove_ocr(&mut self, pack_id: &'static str, label: String, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        if self.snapshot_ui.removing {
            return;
        }
        self.snapshot_ui.removing = true;
        cx.notify();
        let pack_owned = pack_id.to_owned();
        let task = self
            .runtime
            .spawn(async move { models::snapshot_ocr_remove(&snapshot, pack_owned).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.snapshot_ui.removing = false;
                match result {
                    Ok(Ok(status)) => {
                        this.ocr = Some(status);
                        this.snapshot_ui.deleting = None;
                        let key = match pack_id {
                            "base" => Some("snapshotEnabled"),
                            models::INPAINT_PACK_ID => Some("snapshotInpaintEnabled"),
                            _ => None,
                        };
                        if let Some(key) = key
                            && flag(&this.store.snapshot(), key)
                            && !this.change(
                                SettingsChange::Snapshot,
                                |settings| {
                                    settings.extra.insert(key.into(), false.into());
                                },
                                cx,
                            )
                        {
                            return;
                        }
                        this.status(
                            ui_fmt!(
                                "settings.snapshot.ocr_removal.model_delete_done",
                                label = label
                            ),
                            cx,
                        );
                    }
                    Ok(Err(error)) => {
                        this.snapshot_ui.deleting = None;
                        this.error(error, cx);
                    }
                    Err(error) => {
                        this.snapshot_ui.deleting = None;
                        this.error(error.to_string(), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn estimated_download_size(pack_id: &str) -> String {
    ui_fmt!(
        "settings.snapshot.ocr_row.approximate_size",
        format_bytes(models::approx_ocr_bytes(pack_id))
    )
}

pub(crate) fn snapshot_download_details(pack_id: &str) -> (&'static str, String, &'static str) {
    let (intro, label, license_url) = match pack_id {
        "base" => (
            ui_text!("settings.snapshot.dialog.confirm_need_model"),
            "PP-OCRv6 small",
            RAPID_OCR_LICENSE_URL,
        ),
        models::INPAINT_PACK_ID => (
            ui_text!("settings.snapshot.dialog.confirm_need_model"),
            ui_text!("settings.snapshot.ocr_pack.inpaint_title"),
            LAMA_LICENSE_URL,
        ),
        _ => (
            ui_text!("settings.snapshot.dialog.confirm_pack_desc"),
            ocr_pack(pack_id).label,
            RAPID_OCR_LICENSE_URL,
        ),
    };
    let size = estimated_download_size(pack_id);
    (intro, format!("• {label}（{size}）"), license_url)
}

#[derive(Clone, Copy, Debug)]
struct OcrPackMeta {
    label: &'static str,
    hint: &'static str,
    mark: &'static str,
    flag_code: Option<&'static str>,
}

fn ocr_pack(id: &str) -> OcrPackMeta {
    let (label, hint, mark, flag_code) = match id {
        "base" => (
            ui_text!("settings.snapshot.ocr_base_model"),
            ui_text!("settings.snapshot.ocr_pack.base"),
            "",
            None,
        ),
        models::INPAINT_PACK_ID => (
            ui_text!("settings.snapshot.ocr_pack.inpaint_title"),
            ui_text!("settings.snapshot.ocr_pack.inpaint_hint"),
            "",
            None,
        ),
        "korean" => (
            ui_text!("settings.snapshot.ocr_pack.korean"),
            ui_text!("settings.snapshot.ocr_pack.hangul"),
            "",
            Some("kr"),
        ),
        "cyrillic" => (
            ui_text!("settings.snapshot.ocr_script.cyrillic"),
            ui_text!("settings.snapshot.ocr_pack.cyrillic"),
            "Ж",
            None,
        ),
        "arabic" => (
            ui_text!("settings.snapshot.ocr_script.arabic"),
            ui_text!("settings.snapshot.ocr_pack.arabic"),
            "ع",
            None,
        ),
        "th" => (
            ui_text!("settings.snapshot.ocr_script.thai"),
            ui_text!("settings.snapshot.ocr_pack.thai"),
            "",
            Some("th"),
        ),
        "devanagari" => (
            ui_text!("settings.snapshot.ocr_script.devanagari"),
            ui_text!("settings.snapshot.ocr_pack.devanagari"),
            "अ",
            None,
        ),
        "ta" => (
            ui_text!("settings.snapshot.ocr_script.tamil"),
            ui_text!("settings.snapshot.ocr_pack.tamil"),
            "த",
            None,
        ),
        "te" => (
            ui_text!("settings.snapshot.ocr_script.telugu"),
            ui_text!("settings.snapshot.ocr_pack.telugu"),
            "త",
            None,
        ),
        _ => (
            ui_text!("settings.snapshot.additional_languages"),
            "",
            "",
            None,
        ),
    };
    OcrPackMeta {
        label,
        hint,
        mark,
        flag_code,
    }
}
