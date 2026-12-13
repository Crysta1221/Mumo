use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, SharedString, Styled, div,
    prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{
    snapshot::models::{self, OcrDownloadProgress},
    theme::{DEFAULT_THEME_ID, PRESETS},
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    assets::{PhosphorIcon as I, PhosphorWeight, icon, icon_weighted},
    components::{
        ButtonSize, ButtonVariant, DialogSize, mumo_button, mumo_dialog, mumo_icon_button,
        mumo_progress, mumo_switch,
    },
    motion::rgba_alpha,
    settings::{
        SettingsChange, format_bytes,
        parts::{group_row, group_surface, row_copy},
        snapshot_download_details,
    },
    turn_config::load_models,
};

use super::{
    OnboardingView, Step,
    models::{OnboardingRole, role_pin},
};

pub(super) struct SnapshotDownloadDialog {
    pub(super) pack_id: &'static str,
    pub(super) title: String,
    pub(super) phase: SnapshotDialogPhase,
}

pub(super) enum SnapshotDialogPhase {
    Confirm,
    Active {
        id: Uuid,
        phase: &'static str,
        received: u64,
        total: u64,
        cancelling: bool,
    },
    Complete,
    Error(String),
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
            .is_some_and(|d| matches!(d.phase, SnapshotDialogPhase::Active { .. }))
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
            phase: SnapshotDialogPhase::Confirm,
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
        let id = Uuid::new_v4();
        dialog.phase = SnapshotDialogPhase::Active {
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
                    if let Some(dialog) = &mut this.snapshot_dialog
                        && let SnapshotDialogPhase::Active {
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
                            dialog.phase = SnapshotDialogPhase::Complete;
                        }
                    }
                    Ok(Ok(None)) => {
                        this.snapshot_dialog = None;
                        this.load_ocr_status(cx);
                    }
                    Ok(Err(err)) => {
                        if let Some(dialog) = &mut this.snapshot_dialog {
                            dialog.phase = SnapshotDialogPhase::Error(err.to_string());
                        }
                    }
                    Err(err) => {
                        if let Some(dialog) = &mut this.snapshot_dialog {
                            dialog.phase = SnapshotDialogPhase::Error(err.to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel_snapshot_download(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.snapshot_dialog.as_mut() else {
            return;
        };
        let SnapshotDialogPhase::Active { id, cancelling, .. } = &mut dialog.phase else {
            return;
        };
        if *cancelling {
            return;
        }
        *cancelling = true;
        let cancel_id = *id;
        cx.notify();
        let _ = models::snapshot_ocr_cancel(cancel_id);
    }

    pub(super) fn render_ready(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let scheme = self.scheme;
        let settings = self.store.snapshot();

        let appearance_label = match settings.theme.as_str() {
            "light" => ui_text!("onboarding.appearance.light"),
            "dark" => ui_text!("onboarding.appearance.dark"),
            _ => ui_text!("onboarding.appearance.system"),
        };
        let preset_id = settings
            .extra
            .get("themeId")
            .and_then(Value::as_str)
            .unwrap_or(DEFAULT_THEME_ID);
        let preset_name = PRESETS
            .iter()
            .find(|pr| pr.id == preset_id)
            .map_or("Space", |pr| pr.name);

        let providers = super::list_providers(&self.paths);
        let local_models =
            mumo_core::byok::managed_local::local_models_list(&self.paths).unwrap_or_default();
        let mut provider_names: Vec<String> = providers
            .iter()
            .map(|pr| crate::turn_config::provider_display_name(pr).to_owned())
            .collect();
        if !local_models.is_empty() {
            provider_names.push(ui_text!("onboarding.providers.local_title").to_owned());
        }
        let provider_summary = if provider_names.is_empty() {
            ui_text!("onboarding.ready.no_providers").to_owned()
        } else {
            provider_names.join("・")
        };

        let models = load_models(&self.paths, &settings);
        let find_model = |role: OnboardingRole| -> Option<String> {
            role_pin(&settings, role)
                .and_then(|pin| {
                    models
                        .iter()
                        .find(|m| m.reference == pin && super::models::role_allows(m, role))
                })
                .map(|m| format!("{} / {}", m.provider_name, m.name))
        };
        let translate_label = find_model(OnboardingRole::Translate)
            .unwrap_or_else(|| ui_text!("onboarding.models.unassigned").to_owned());
        let model_summary = if let Some(talk_label) = find_model(OnboardingRole::Talk) {
            ui_fmt!(
                "onboarding.ready.model_summary",
                translate = translate_label,
                talk = talk_label
            )
        } else {
            ui_fmt!(
                "onboarding.ready.model_summary_translate_only",
                translate = translate_label
            )
        };

        let summary_section = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .px(px(2.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ui_text!("onboarding.ready.section_summary")),
            )
            .child(
                group_surface(&p)
                    .child(
                        group_row(&p, false)
                            .child(row_copy(
                                ui_text!("onboarding.ready.row_appearance"),
                                Some(format!("{appearance_label} ／ {preset_name}").as_str()),
                                &p,
                            ))
                            .child(
                                mumo_button(
                                    "ob-edit-appearance",
                                    ButtonVariant::Ghost,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(ui_text!("onboarding.ready.edit"))
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.go_to_step(Step::Appearance, window, cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        group_row(&p, true)
                            .child(row_copy(
                                ui_text!("onboarding.ready.row_providers"),
                                Some(provider_summary.as_str()),
                                &p,
                            ))
                            .child(
                                mumo_button(
                                    "ob-edit-providers",
                                    ButtonVariant::Ghost,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(ui_text!("onboarding.ready.edit"))
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.go_to_step(Step::Providers, window, cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        group_row(&p, true)
                            .child(row_copy(
                                ui_text!("onboarding.ready.row_models"),
                                Some(model_summary.as_str()),
                                &p,
                            ))
                            .child(
                                mumo_button(
                                    "ob-edit-models",
                                    ButtonVariant::Ghost,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(ui_text!("onboarding.ready.edit"))
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.go_to_step(Step::Models, window, cx);
                                    },
                                )),
                            ),
                    ),
            );

        let base_installed = self.ocr.as_ref().is_some_and(|s| s.base_installed);
        let inpaint_installed = self.ocr.as_ref().is_some_and(|s| s.inpaint_installed);
        let snapshot_enabled = settings
            .extra
            .get("snapshotEnabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && base_installed;
        let inpaint_enabled = settings
            .extra
            .get("snapshotInpaintEnabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && inpaint_installed;
        let can_snapshot = cfg!(windows) && self.snapshot.is_some();

        let snapshot_section = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .px(px(2.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ui_text!("onboarding.ready.section_snapshot")),
            )
            .child(
                group_surface(&p)
                    .child(
                        group_row(&p, false)
                            .child(row_copy(
                                ui_text!("onboarding.ready.snapshot_toggle"),
                                None,
                                &p,
                            ))
                            .child(
                                mumo_switch("ob-snapshot-switch", snapshot_enabled, &p, scheme)
                                    .disabled(!can_snapshot || self.is_snapshot_download_active())
                                    .on_toggle(cx.listener(move |this, &next, _, cx| {
                                        if next && !base_installed {
                                            this.open_snapshot_download("base", cx);
                                        } else {
                                            this.patch_settings(
                                                SettingsChange::Snapshot,
                                                |s| {
                                                    s.extra.insert(
                                                        "snapshotEnabled".into(),
                                                        json!(next),
                                                    );
                                                },
                                                cx,
                                            );
                                        }
                                    })),
                            ),
                    )
                    .child(
                        group_row(&p, true)
                            .child(row_copy(
                                ui_text!("onboarding.ready.inpaint_toggle"),
                                None,
                                &p,
                            ))
                            .child(
                                mumo_switch("ob-inpaint-switch", inpaint_enabled, &p, scheme)
                                    .disabled(!can_snapshot || self.is_snapshot_download_active())
                                    .on_toggle(cx.listener(move |this, &next, _, cx| {
                                        if next && !inpaint_installed {
                                            this.open_snapshot_download(
                                                models::INPAINT_PACK_ID,
                                                cx,
                                            );
                                        } else {
                                            this.patch_settings(
                                                SettingsChange::Snapshot,
                                                |s| {
                                                    s.extra.insert(
                                                        "snapshotInpaintEnabled".into(),
                                                        json!(next),
                                                    );
                                                },
                                                cx,
                                            );
                                        }
                                    })),
                            ),
                    ),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .w_full()
            .child(summary_section)
            .child(snapshot_section)
            .into_any_element()
    }

    pub(super) fn render_snapshot_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.snapshot_dialog.as_ref()?;
        let p = self.palette;
        let scheme = self.scheme;
        let active = self.is_snapshot_download_active();

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.foreground.rgb()))
                    .child(SharedString::from(dialog.title.clone())),
            )
            .when(!active, |hdr| {
                hdr.child(
                    mumo_icon_button(
                        "ob-dlg-close-x",
                        I::X,
                        ui_text!("settings.snapshot.dialog.close"),
                        ButtonSize::IconSm,
                        &p,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.snapshot_dialog = None;
                        cx.notify();
                    })),
                )
            });

        let (body, footer): (AnyElement, AnyElement) = match &dialog.phase {
            SnapshotDialogPhase::Confirm => {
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
                        mumo_button("ob-dlg-license", ButtonVariant::Ghost, ButtonSize::Sm, &p)
                            .text_color(rgb(p.primary.rgb()))
                            .child(ui_text!("settings.snapshot.dialog.license"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Err(error) = open::that(license_url) {
                                    this.show_error(error.to_string(), cx);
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
                                    "ob-dlg-cancel",
                                    ButtonVariant::Outline,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(ui_text!("common.cancel"))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.snapshot_dialog = None;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                mumo_button(
                                    "ob-dlg-start",
                                    ButtonVariant::Default,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(icon(I::DownloadSimple, 16.))
                                .child(ui_text!("settings.snapshot.ocr_row.label_5"))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.begin_snapshot_download(cx);
                                    },
                                )),
                            ),
                    )
                    .into_any_element();
                (body, footer)
            }
            SnapshotDialogPhase::Active {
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
                let body = div()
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
                    .child(
                        div()
                            .w_full()
                            .max_w(px(256.))
                            .child(mumo_progress("ob-dlg-progress", fraction, &p).height(6.)),
                    )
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
                            "ob-dlg-abort",
                            ButtonVariant::Outline,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(*cancelling)
                        .child(ui_text!("common.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_snapshot_download(cx);
                        })),
                    )
                    .into_any_element();
                (body, footer)
            }
            SnapshotDialogPhase::Complete => {
                let body = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(140.))
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_color(rgb(p.primary.rgb()))
                            .child(icon_weighted(I::CheckCircle, 36., PhosphorWeight::Fill)),
                    )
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
                            "ob-dlg-done",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(ui_text!("settings.snapshot.dialog.done"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.snapshot_dialog = None;
                            cx.notify();
                        })),
                    )
                    .into_any_element();
                (body, footer)
            }
            SnapshotDialogPhase::Error(err) => {
                let body = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(120.))
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(10.))
                            .p(px(12.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(rgba_alpha(p.destructive, 0.35))
                            .bg(rgba_alpha(p.destructive, 0.08))
                            .text_color(rgb(p.destructive.rgb()))
                            .child(icon(I::WarningCircle, 18.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(ui_text!("settings.snapshot.dialog.failed")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(18.))
                                            .child(SharedString::from(err.clone())),
                                    ),
                            ),
                    )
                    .into_any_element();
                let footer = div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        mumo_button(
                            "ob-dlg-err-close",
                            ButtonVariant::Outline,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(ui_text!("settings.snapshot.dialog.close"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.snapshot_dialog = None;
                            cx.notify();
                        })),
                    )
                    .child(
                        mumo_button(
                            "ob-dlg-retry",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .child(ui_text!("settings.snapshot.dialog.retry"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.begin_snapshot_download(cx);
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
            .p(px(20.))
            .child(header)
            .child(body)
            .child(footer);

        Some(
            mumo_dialog(
                "ob-snapshot-dialog",
                true,
                DialogSize::Center,
                &p,
                scheme,
                content,
            )
            .on_dismiss(cx.listener(move |this, _, _, cx| {
                if !active {
                    this.snapshot_dialog = None;
                    cx.notify();
                }
            }))
            .into_any_element(),
        )
    }
}
