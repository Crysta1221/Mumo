use crate::settings::{SettingsChange, SettingsSection, SettingsView, flag, format_bytes, parts};
use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, flag_image, icon, icon_weighted, spinning_svg},
    components::{
        ButtonSize, ButtonVariant, DialogSize, dialog::confirm_delete_dialog, mumo_button,
        mumo_dialog, mumo_icon_button, mumo_progress, mumo_switch,
    },
    motion::rgba_alpha,
};
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, IntoElement, ParentElement, SharedString, Styled, div,
    img, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{
    snapshot::models::{self, OcrDownloadProgress},
    storage::SettingsFile,
};
use uuid::Uuid;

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
            .is_some_and(|d| matches!(d.phase, DownloadDialogPhase::Active { .. }))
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
    phase: DownloadDialogPhase,
}

enum DownloadDialogPhase {
    Confirm,
    Active {
        id: Uuid,
        phase: &'static str,
        received: u64,
        total: u64,
        cancelling: bool,
    },
    Complete,
    Error,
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
            phase: DownloadDialogPhase::Confirm,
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
            phase: DownloadDialogPhase::Confirm,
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
        if matches!(dialog.phase, DownloadDialogPhase::Active { .. }) {
            return;
        }
        let pack_id = dialog.pack_id;
        let id = Uuid::new_v4();
        if dialog.started_from_toggle {
            dialog.auto_enable = true;
            if pack_id == models::INPAINT_PACK_ID {
                self.snapshot_ui.pending_enable_inpaint = true;
            } else if pack_id == "base" {
                self.snapshot_ui.pending_enable_base = true;
            }
        }
        dialog.phase = DownloadDialogPhase::Active {
            id,
            phase: "prepare",
            received: 0,
            total: 0,
            cancelling: false,
        };
        cx.notify();

        let (sender, mut progress) = tokio::sync::mpsc::unbounded_channel::<OcrDownloadProgress>();
        let pack_owned = pack_id.to_owned();
        let task = self.runtime.spawn(async move {
            models::snapshot_ocr_install(&snapshot, pack_owned, id, sender).await
        });
        cx.spawn(async move |this, cx| {
            while let Some(update) = progress.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(dialog) = &mut this.snapshot_ui.dialog
                        && let DownloadDialogPhase::Active {
                            id: active_id,
                            phase,
                            received,
                            total,
                            ..
                        } = &mut dialog.phase
                        && *active_id == id
                    {
                        *phase = update.phase;
                        *received = update.received;
                        *total = update.total;
                        cx.notify();
                    }
                });
            }
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(status))) => {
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
                            dialog.phase = DownloadDialogPhase::Complete;
                        }
                    }
                    Ok(Ok(None)) => {
                        // Cancelled cleanly.
                        this.snapshot_ui.pending_enable_base = false;
                        this.snapshot_ui.pending_enable_inpaint = false;
                        this.snapshot_ui.dialog = None;
                        this.load_ocr_status(cx);
                    }
                    Ok(Err(error)) => {
                        this.snapshot_ui.pending_enable_base = false;
                        this.snapshot_ui.pending_enable_inpaint = false;
                        this.error(error, cx);
                        if let Some(dialog) = &mut this.snapshot_ui.dialog {
                            dialog.auto_enable = false;
                            dialog.phase = DownloadDialogPhase::Error;
                        }
                    }
                    Err(error) => {
                        this.snapshot_ui.pending_enable_base = false;
                        this.snapshot_ui.pending_enable_inpaint = false;
                        this.error(error.to_string(), cx);
                        if let Some(dialog) = &mut this.snapshot_ui.dialog {
                            dialog.auto_enable = false;
                            dialog.phase = DownloadDialogPhase::Error;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel_dialog_download(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.snapshot_ui.dialog
            && let DownloadDialogPhase::Active { id, cancelling, .. } = &mut dialog.phase
            && !*cancelling
        {
            *cancelling = true;
            models::snapshot_ocr_cancel(*id);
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
        let snapshot_settings = self.store.snapshot();
        let enabled = flag(&snapshot_settings, "snapshotEnabled");
        let inpaint_enabled = flag(&snapshot_settings, "snapshotInpaintEnabled");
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
                        if pack_id == "base" && enabled {
                            this.set_extra(SettingsChange::Snapshot, "snapshotEnabled", false, cx);
                        } else if pack_id == models::INPAINT_PACK_ID && inpaint_enabled {
                            this.set_extra(
                                SettingsChange::Snapshot,
                                "snapshotInpaintEnabled",
                                false,
                                cx,
                            );
                        }
                        this.status(
                            ui_fmt!(
                                "settings.snapshot.remove_ocr.model_delete_done",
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

    pub(in crate::settings) fn snapshot_page(
        &self,
        settings: &SettingsFile,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let enabled = flag(settings, "snapshotEnabled");
        let inpaint_enabled = flag(settings, "snapshotInpaintEnabled");
        let base_installed = self
            .ocr
            .as_ref()
            .is_some_and(|status| status.base_installed);
        let available = cfg!(windows) && self.snapshot.is_some();
        let locked = self.snapshot_ui.is_locked();
        let has_translation_model = self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.has_translation_model());
        let readiness_notice = if available && self.ocr.is_some() {
            match (base_installed, has_translation_model) {
                (true, true) => None,
                (false, true) => Some((
                    ui_text!("settings.snapshot.snapshot_page.readiness_missing_ocr"),
                    false,
                )),
                (true, false) => Some((
                    ui_text!("settings.snapshot.snapshot_page.readiness_missing_model"),
                    true,
                )),
                (false, false) => Some((
                    ui_text!("settings.snapshot.snapshot_page.readiness_missing_both"),
                    true,
                )),
            }
        } else {
            None
        };

        let toggles = parts::group_surface(&p)
            .opacity(if available { 1.0 } else { 0.55 })
            .child(
                parts::group_row(&p, false)
                    .child(
                        div()
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(icon(I::Crop, 18.)),
                    )
                    .child(parts::row_copy(
                        ui_text!("settings.snapshot.snapshot_page.snapshot_enabled"),
                        Some(ui_text!(
                            "settings.snapshot.snapshot_page.region_translation_display"
                        )),
                        &p,
                    ))
                    .child(
                        mumo_switch(
                            "snapshotEnabled",
                            enabled || self.snapshot_ui.pending_enable_base,
                            &p,
                            self.scheme,
                        )
                        .disabled(!available || self.ocr.is_none() || locked)
                        .accessibility_label(ui_text!(
                            "settings.snapshot.snapshot_page.snapshot_enabled"
                        ))
                        .on_toggle({
                            let entity = cx.entity().downgrade();
                            move |&checked, _, cx| {
                                let _ = entity.update(cx, |this, cx| {
                                    if !checked {
                                        this.snapshot_ui.pending_enable_base = false;
                                        this.set_extra(
                                            SettingsChange::Snapshot,
                                            "snapshotEnabled",
                                            false,
                                            cx,
                                        );
                                        return;
                                    }
                                    if this
                                        .ocr
                                        .as_ref()
                                        .is_some_and(|status| status.base_installed)
                                    {
                                        this.set_extra(
                                            SettingsChange::Snapshot,
                                            "snapshotEnabled",
                                            true,
                                            cx,
                                        );
                                    } else {
                                        this.open_confirm_download_dialog("base", true, cx);
                                    }
                                });
                            }
                        }),
                    ),
            )
            .child(
                parts::group_row(&p, true)
                    .child(
                        div()
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(icon(I::Image, 18.)),
                    )
                    .child(parts::row_copy(
                        ui_text!("settings.snapshot.snapshot_page.inpaint_enabled"),
                        Some(&format!(
                            "{} {}",
                            ui_text!("settings.snapshot.snapshot_page.inpaint_desc"),
                            ui_text!("settings.snapshot.snapshot_page.inpaint_optional")
                        )),
                        &p,
                    ))
                    .child(
                        mumo_switch(
                            "snapshotInpaintEnabled",
                            inpaint_enabled || self.snapshot_ui.pending_enable_inpaint,
                            &p,
                            self.scheme,
                        )
                        .disabled(!available || self.ocr.is_none() || locked)
                        .accessibility_label(ui_text!(
                            "settings.snapshot.snapshot_page.inpaint_enabled"
                        ))
                        .on_toggle({
                            let entity = cx.entity().downgrade();
                            move |&checked, _, cx| {
                                let _ = entity.update(cx, |this, cx| {
                                    if !checked {
                                        this.snapshot_ui.pending_enable_inpaint = false;
                                        this.set_extra(
                                            SettingsChange::Snapshot,
                                            "snapshotInpaintEnabled",
                                            false,
                                            cx,
                                        );
                                        return;
                                    }
                                    if this
                                        .ocr
                                        .as_ref()
                                        .is_some_and(|status| status.inpaint_installed)
                                    {
                                        this.set_extra(
                                            SettingsChange::Snapshot,
                                            "snapshotInpaintEnabled",
                                            true,
                                            cx,
                                        );
                                    } else {
                                        this.open_confirm_download_dialog(
                                            models::INPAINT_PACK_ID,
                                            true,
                                            cx,
                                        );
                                    }
                                });
                            }
                        }),
                    ),
            );

        let model_heading = parts::section_heading().child(parts::row_copy(
            ui_text!("settings.snapshot.snapshot_page.ocr_model"),
            None,
            &p,
        ));
        let mut models_card = parts::group_surface(&p);
        match &self.ocr {
            None => {
                if available {
                    models_card = models_card.child(
                        div()
                            .min_h(px(112.))
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(8.))
                            .text_size(px(14.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(if cx.reduce_motion() {
                                icon(I::CircleNotch, 24.).into_any_element()
                            } else {
                                spinning_svg(
                                    "circle-notch",
                                    24.,
                                    1000,
                                    rgb(p.muted_foreground.rgb()).into(),
                                )
                                .into_any_element()
                            })
                            .child(ui_text!("settings.snapshot.snapshot_page.model_2")),
                    );
                } else {
                    models_card = models_card.child(self.ocr_row("base", false, 0, false, cx));
                }
            }
            Some(status) => {
                models_card = models_card
                    .child(self.ocr_row(
                        "base",
                        status.base_installed,
                        status.base_size_bytes,
                        base_installed,
                        cx,
                    ))
                    .child(
                        div()
                            .border_t_1()
                            .border_color(rgb(p.border.rgb()))
                            .pt(px(12.))
                            .pb(px(4.))
                            .child(
                                div()
                                    .px(px(16.))
                                    .pb(px(4.))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child(ui_text!(
                                        "settings.snapshot.snapshot_page.add_language"
                                    )),
                            )
                            .children(status.packs.iter().enumerate().map(|(index, pack)| {
                                self.ocr_row(
                                    pack.id,
                                    pack.installed,
                                    pack.size_bytes,
                                    base_installed,
                                    cx,
                                )
                                .when(index > 0, |row| {
                                    row.border_t_1().border_color(rgba_alpha(p.border, 0.6))
                                })
                            })),
                    );
            }
        }

        let inpaint_section = match &self.ocr {
            Some(status) => Some(parts::settings_group(
                parts::section_heading().child(parts::row_copy(
                    ui_text!("settings.snapshot.snapshot_page.inpaint_model"),
                    None,
                    &p,
                )),
                parts::group_surface(&p).child(self.ocr_row(
                    models::INPAINT_PACK_ID,
                    status.inpaint_installed,
                    status.inpaint_size_bytes,
                    base_installed,
                    cx,
                )),
            )),
            None if !available => Some(parts::settings_group(
                parts::section_heading().child(parts::row_copy(
                    ui_text!("settings.snapshot.snapshot_page.inpaint_model"),
                    None,
                    &p,
                )),
                parts::group_surface(&p).child(self.ocr_row(
                    models::INPAINT_PACK_ID,
                    false,
                    0,
                    false,
                    cx,
                )),
            )),
            None => None,
        };

        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .when(!available, |body| {
                body.child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(p.muted_foreground.rgb()))
                        .child(ui_text!("settings.snapshot.snapshot_page.label")),
                )
            })
            .when_some(readiness_notice, |body, (notice, needs_model)| {
                body.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .px(px(16.))
                        .py(px(12.))
                        .rounded(px(14.))
                        .border_1()
                        .border_color(rgba_alpha(p.status.warn.color, 0.35))
                        .bg(rgba_alpha(p.status.warn.color, 0.08))
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .min_w(px(180.))
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(13.))
                                .text_color(rgb(p.foreground.rgb()))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(rgb(p.status.warn.color.rgb()))
                                        .child(icon(I::WarningCircle, 16.)),
                                )
                                .child(notice),
                        )
                        .when(needs_model, |row| {
                            row.child(
                                mumo_button(
                                    "snapshot-readiness-open-models",
                                    ButtonVariant::Outline,
                                    ButtonSize::Sm,
                                    &p,
                                )
                                .child(ui_text!("settings.snapshot.snapshot_page.open_models"))
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.navigate(SettingsSection::Models, true, window, cx);
                                    },
                                )),
                            )
                        }),
                )
            })
            .child(toggles)
            .child(parts::settings_group(model_heading, models_card))
            .children(inpaint_section)
            .into_any_element()
    }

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
        let is_active = matches!(dialog.phase, DownloadDialogPhase::Active { .. });
        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.foreground.rgb()))
                    .child(SharedString::from(dialog.title.clone())),
            )
            .when(!is_active, |hdr| {
                hdr.child(
                    mumo_icon_button(
                        "snapshot-dialog-close-x",
                        I::X,
                        ui_text!("settings.snapshot.dialog.close"),
                        ButtonSize::IconSm,
                        &p,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_snapshot_download_dialog();
                        cx.notify();
                    })),
                )
            });

        let (body, footer): (AnyElement, AnyElement) = match &dialog.phase {
            DownloadDialogPhase::Confirm => {
                let (intro, item_label, license_url) = snapshot_download_details(dialog.pack_id);
                let body = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(120.))
                    .gap(px(12.))
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(intro)
                    .child(
                        div()
                            .pl(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.foreground.rgb()))
                            .child(item_label),
                    )
                    .child(ui_text!("settings.snapshot.dialog.confirm_retention"))
                    .into_any_element();
                let footer = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        mumo_button(
                            "snapshot-dialog-license",
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            &p,
                        )
                        .text_color(rgb(p.primary.rgb()))
                        .child(ui_text!("settings.snapshot.dialog.license"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Err(error) = open::that(license_url) {
                                this.error(error.to_string(), cx);
                            }
                        })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                mumo_button(
                                    "snapshot-dialog-cancel",
                                    ButtonVariant::Outline,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(ui_text!("common.cancel"))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.close_snapshot_download_dialog();
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                mumo_button(
                                    "snapshot-dialog-start",
                                    ButtonVariant::Default,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(icon(I::DownloadSimple, 16.))
                                .child(ui_text!("settings.snapshot.ocr_row.label_5"))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.begin_dialog_download(cx);
                                    },
                                )),
                            ),
                    )
                    .into_any_element();
                (body, footer)
            }
            DownloadDialogPhase::Active {
                phase,
                received,
                total,
                cancelling,
                ..
            } => {
                let fraction = (*total > 0).then(|| (*received as f32 / *total as f32).min(1.0));
                let percent = fraction.map(|f| (f * 100.0).round().min(100.0) as u32);
                let status_label = if *cancelling {
                    ui_text!("settings.snapshot.dialog.cancelling").to_owned()
                } else if *phase == "prepare" {
                    ui_text!("settings.snapshot.dialog.prepare").to_owned()
                } else {
                    let base_label = if *phase == "verify" {
                        ui_text!("settings.snapshot.dialog.verifying")
                    } else {
                        ui_text!("settings.snapshot.dialog.downloading")
                    };
                    match percent {
                        Some(pct) => format!("{base_label} · {pct}%"),
                        None => base_label.to_owned(),
                    }
                };
                let body =
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h(px(140.))
                        .items_center()
                        .justify_center()
                        .gap(px(12.))
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(status_label),
                        )
                        .child(div().w_full().max_w(px(256.)).child(
                            mumo_progress("snapshot-dialog-progress", fraction, &p).height(6.),
                        ))
                        .when(*total > 0, |col| {
                            col.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child(format!(
                                        "{} / {}",
                                        format_bytes(*received),
                                        format_bytes(*total)
                                    )),
                            )
                        })
                        .into_any_element();
                let footer = div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(
                        mumo_button(
                            "snapshot-dialog-abort",
                            ButtonVariant::Outline,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(*cancelling)
                        .child(ui_text!("common.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_dialog_download(cx);
                        })),
                    )
                    .into_any_element();
                (body, footer)
            }
            DownloadDialogPhase::Complete => {
                let good = p.status.good.color;
                let body = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(140.))
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child(div().text_color(rgb(good.rgb())).child(icon_weighted(
                        I::CheckCircle,
                        36.,
                        PhosphorWeight::Fill,
                    )))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.foreground.rgb()))
                            .child(ui_text!("settings.snapshot.dialog.complete")),
                    )
                    .into_any_element();
                let footer = div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(
                        mumo_button(
                            "snapshot-dialog-done",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(ui_text!("settings.snapshot.dialog.done"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_snapshot_download_dialog();
                            cx.notify();
                        })),
                    )
                    .into_any_element();
                (body, footer)
            }
            DownloadDialogPhase::Error => {
                let body = div()
                    .text_size(px(14.))
                    .child(ui_text!("settings.snapshot.dialog.failed"))
                    .into_any_element();
                let footer = div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        mumo_button(
                            "snapshot-dialog-error-close",
                            ButtonVariant::Outline,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(ui_text!("settings.snapshot.dialog.close"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_snapshot_download_dialog();
                            cx.notify();
                        })),
                    )
                    .child(
                        mumo_button(
                            "snapshot-dialog-retry",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(icon(I::ArrowClockwise, 16.))
                        .child(ui_text!("settings.snapshot.dialog.retry"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.begin_dialog_download(cx);
                        })),
                    )
                    .into_any_element();
                (body, footer)
            }
        };

        let content = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .child(header)
            .child(body)
            .child(footer);

        Some(
            mumo_dialog(
                "snapshot-ocr-dialog",
                true,
                DialogSize::Center,
                &p,
                scheme,
                content,
            )
            .max_width(440.0)
            .on_dismiss(cx.listener(|this, _, _, cx| {
                if !this.snapshot_ui.is_download_active() {
                    this.close_snapshot_download_dialog();
                    cx.notify();
                }
            }))
            .into_any_element(),
        )
    }

    fn ocr_row(
        &self,
        id: &'static str,
        installed: bool,
        size: u64,
        base_installed: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let primary_model = id == "base" || id == models::INPAINT_PACK_ID;
        let base = id == "base";
        let inpaint = id == models::INPAINT_PACK_ID;
        let locked = self.snapshot_ui.is_locked();
        let (label, hint, mark, flag_code) = ocr_pack(id);
        let size_label = if installed && size > 0 {
            format_bytes(size)
        } else {
            estimated_download_size(id)
        };
        let good = p.status.good.color;
        let row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .min_h(px(if primary_model { 64. } else { 52. }))
            .px(px(16.))
            .py(px(if primary_model { 12. } else { 8. }))
            .when(primary_model, |row| row.flex_wrap())
            .when(!primary_model, |row| {
                row.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .rounded_full()
                        .bg(rgb(p.muted.rgb()))
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(flag_code.and_then(|code| flag_image(code, 56)).map_or_else(
                            || div().child(mark).into_any_element(),
                            |image| img(image).size(px(28.)).into_any_element(),
                        )),
                )
            })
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
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(label),
                            )
                            .when(installed, |title| {
                                title.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .text_color(rgb(good.rgb()))
                                        .when(primary_model, |badge| {
                                            badge
                                                .rounded_full()
                                                .bg(rgba_alpha(good, 0.15))
                                                .px(px(8.))
                                                .py(px(2.))
                                                .text_size(px(12.))
                                                .font_weight(FontWeight::MEDIUM)
                                        })
                                        .child(icon_weighted(
                                            I::CheckCircle,
                                            14.,
                                            PhosphorWeight::Fill,
                                        ))
                                        .when(primary_model, |badge| {
                                            badge.child(ui_text!(
                                                "settings.snapshot.ocr_row.installed"
                                            ))
                                        }),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(format!("{hint} / {size_label}")),
                    ),
            );
        let action: AnyElement = if installed {
            let delete_label = if primary_model {
                label.to_owned()
            } else {
                ui_fmt!("settings.snapshot.ocr_row.pack_suffix", label = label)
            };
            mumo_button(
                format!("ocr-remove-{id}"),
                ButtonVariant::Destructive,
                ButtonSize::IconSm,
                &p,
            )
            .disabled(!cfg!(windows) || self.snapshot.is_none() || locked)
            .accessibility_label(ui_fmt!("settings.snapshot.ocr_row.remove", model = label))
            .child(icon(I::Trash, 16.))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.snapshot_ui.is_locked() {
                    return;
                }
                this.snapshot_ui.deleting = Some(DeleteTarget {
                    pack_id: id,
                    label: delete_label.clone(),
                });
                cx.notify();
            }))
            .into_any_element()
        } else {
            let download_label = if primary_model {
                label.to_owned()
            } else {
                ui_fmt!("settings.snapshot.ocr_row.pack_suffix", label = label)
            };
            let blocked = !cfg!(windows)
                || self.snapshot.is_none()
                || locked
                || (!base && !inpaint && !base_installed);
            mumo_button(
                format!("ocr-install-{id}"),
                if base {
                    ButtonVariant::Default
                } else {
                    ButtonVariant::Outline
                },
                ButtonSize::Sm,
                &p,
            )
            .disabled(blocked)
            .child(icon(I::DownloadSimple, 16.))
            .child(ui_text!("settings.snapshot.ocr_row.label_5"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.start_direct_download(id, download_label.clone(), cx);
            }))
            .into_any_element()
        };
        row.child(action)
    }
}

fn estimated_download_size(pack_id: &str) -> String {
    ui_fmt!(
        "settings.snapshot.ocr_row.label_4",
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
            ocr_pack(pack_id).0,
            RAPID_OCR_LICENSE_URL,
        ),
    };
    let size = estimated_download_size(pack_id);
    (intro, format!("• {label}（{size}）"), license_url)
}

fn ocr_pack(
    id: &str,
) -> (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
) {
    match id {
        "base" => (
            ui_text!("settings.snapshot.snapshot_page.model_3"),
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
            ui_text!("settings.snapshot.ocr_pack_label.label"),
            ui_text!("settings.snapshot.ocr_pack.cyrillic"),
            "Ж",
            None,
        ),
        "arabic" => (
            ui_text!("settings.snapshot.ocr_pack_label.label_2"),
            ui_text!("settings.snapshot.ocr_pack.arabic"),
            "ع",
            None,
        ),
        "th" => (
            ui_text!("settings.snapshot.ocr_pack_label.label_3"),
            ui_text!("settings.snapshot.ocr_pack.thai"),
            "",
            Some("th"),
        ),
        "devanagari" => (
            ui_text!("settings.snapshot.ocr_pack_label.label_4"),
            ui_text!("settings.snapshot.ocr_pack.devanagari"),
            "अ",
            None,
        ),
        "ta" => (
            ui_text!("settings.snapshot.ocr_pack_label.label_5"),
            ui_text!("settings.snapshot.ocr_pack.tamil"),
            "த",
            None,
        ),
        "te" => (
            ui_text!("settings.snapshot.ocr_pack_label.label_6"),
            ui_text!("settings.snapshot.ocr_pack.telugu"),
            "త",
            None,
        ),
        _ => (
            ui_text!("settings.snapshot.ocr_pack_label.language"),
            "",
            "",
            None,
        ),
    }
}
