use gpui_kit::{ClipboardItem, img};
use mumo_core::updater::{
    self, AvailableUpdate, DownloadProgress, StagedUpdate, UpdateCheck, UpdaterBackend as _,
};

use crate::assets::{PhosphorWeight, app_icon_image, icon_weighted};
use crate::components::mumo_progress;

use crate::settings::*;

/// State machine of the update flow on the About page.
pub(in crate::settings) enum AboutState {
    Idle,
    Checking,
    UpToDate,
    Available(AvailableUpdate),
    Downloading {
        update: AvailableUpdate,
        received: u64,
        total: u64,
    },
    ReadyToInstall {
        update: AvailableUpdate,
        staged: StagedUpdate,
    },
}

/// `autoCheckUpdates` defaults to true when the key is absent.
pub(in crate::settings) fn auto_check_enabled(settings: &SettingsFile) -> bool {
    settings
        .extra
        .get("autoCheckUpdates")
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

impl SettingsView {
    /// Initializes the page state for the current dialog session.
    pub(in crate::settings) fn begin_about(&mut self, cx: &mut Context<Self>) {
        if self.about.is_some() {
            return;
        }
        self.about = Some(match self.about_update.clone() {
            Some(update) => AboutState::Available(update),
            None => AboutState::Idle,
        });
        cx.notify();
    }

    /// Check once at startup and keep failures out of the settings UI.
    pub(in crate::settings) fn check_updates_quietly(&mut self, cx: &mut Context<Self>) {
        let task = self.spawn_update_check();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(Ok(UpdateCheck::Available(update))) = result
                    && !this.about_busy
                    && matches!(this.about, None | Some(AboutState::Idle))
                    && auto_check_enabled(&this.store.snapshot())
                {
                    this.about_update = Some(update.clone());
                    if this.about.is_some() {
                        this.about = Some(AboutState::Available(update));
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Manual check from the About page; its result drives the state machine.
    fn check_updates(&mut self, cx: &mut Context<Self>) {
        if self.about_busy {
            return;
        }
        self.about_busy = true;
        self.about = Some(AboutState::Checking);
        let task = self.spawn_update_check();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.about_busy = false;
                match result {
                    Ok(Ok(UpdateCheck::Available(update))) => {
                        this.about_update = Some(update.clone());
                        this.about = Some(AboutState::Available(update));
                    }
                    Ok(Ok(UpdateCheck::Current)) => {
                        this.about_update = None;
                        this.about = Some(AboutState::UpToDate);
                    }
                    Ok(Ok(UpdateCheck::Unavailable)) => {
                        this.about_update = None;
                        this.about = Some(AboutState::Idle);
                        this.status(ui_text!("settings.about.updates.release_missing"), cx);
                    }
                    Ok(Err(error)) => {
                        this.about = Some(AboutState::Idle);
                        this.error(error, cx);
                    }
                    Err(error) => {
                        this.about = Some(AboutState::Idle);
                        this.error(error.to_string(), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn spawn_update_check(&self) -> tokio::task::JoinHandle<Result<UpdateCheck, String>> {
        self.runtime.spawn(async move {
            match updater::GitHubReleasesBackend::portable() {
                Ok(backend) => backend.check().await,
                Err(error) => Err(error),
            }
        })
    }

    fn download_and_install_update(&mut self, update: AvailableUpdate, cx: &mut Context<Self>) {
        if self.about_busy {
            return;
        }
        self.about_busy = true;
        self.about = Some(AboutState::Downloading {
            update: update.clone(),
            received: 0,
            total: update.installer.as_ref().and_then(|a| a.size).unwrap_or(0),
        });
        cx.notify();

        let (sender, mut progress) = tokio::sync::mpsc::unbounded_channel::<DownloadProgress>();
        let update_for_task = update.clone();
        let task = self.runtime.spawn(async move {
            let backend = updater::GitHubReleasesBackend::portable()?;
            backend.download_update(&update_for_task, sender).await
        });

        cx.spawn(async move |this, cx| {
            while let Some(p) = progress.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(AboutState::Downloading {
                        received, total, ..
                    }) = &mut this.about
                    {
                        *received = p.received;
                        *total = p.total;
                        cx.notify();
                    }
                });
            }
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.about_busy = false;
                match result {
                    Ok(Ok(staged)) => {
                        this.about = Some(AboutState::ReadyToInstall {
                            update: update.clone(),
                            staged: staged.clone(),
                        });
                        this.apply_staged_update(staged, cx);
                    }
                    Ok(Err(error)) => {
                        this.about = Some(AboutState::Available(update));
                        this.error(error, cx);
                    }
                    Err(error) => {
                        this.about = Some(AboutState::Available(update));
                        this.error(error.to_string(), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_staged_update(&mut self, staged: StagedUpdate, cx: &mut Context<Self>) {
        if let Err(error) = updater::launch_staged_installer(&staged.path) {
            self.error(error, cx);
            return;
        }
        self.status(ui_text!("settings.about.updates.installing"), cx);
        cx.quit();
    }

    pub(in crate::settings) fn about_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let version = mumo_core::app_info::version();

        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(24.))
            .w_full()
            .child(about_header(version, &p))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .gap(px(16.))
                    .child(self.about_update_section(version, cx))
                    .child(self.about_repository_section(cx)),
            )
            .child(about_footer(&p))
            .into_any_element()
    }

    fn about_available_update(&self) -> Option<&AvailableUpdate> {
        match &self.about {
            Some(AboutState::Available(update))
            | Some(AboutState::Downloading { update, .. })
            | Some(AboutState::ReadyToInstall { update, .. }) => Some(update),
            _ => self.about_update.as_ref(),
        }
    }

    fn about_update_description(
        &self,
        version: &str,
        available: Option<&AvailableUpdate>,
    ) -> String {
        match &self.about {
            Some(AboutState::Checking) => ui_text!("settings.about.updates.checking").to_owned(),
            Some(AboutState::Downloading {
                received, total, ..
            }) => {
                if *total > 0 {
                    let percent = ((*received as f64 / *total as f64) * 100.0)
                        .round()
                        .min(100.0) as u32;
                    format!(
                        "{} ({} / {})",
                        ui_fmt!(
                            "settings.about.updates.downloading_pct",
                            percent = percent
                        ),
                        format_bytes(*received),
                        format_bytes(*total),
                    )
                } else {
                    ui_text!("settings.about.updates.downloading").to_owned()
                }
            }
            Some(AboutState::ReadyToInstall { update, .. }) => {
                ui_fmt!("settings.about.updates.available", update.version)
            }
            Some(AboutState::UpToDate) => {
                ui_fmt!("settings.about.updates.current_latest", version = version)
            }
            _ => available.map_or_else(
                || ui_fmt!("settings.about.updates.current", version = version),
                |update| ui_fmt!("settings.about.updates.available", update.version),
            ),
        }
    }

    fn about_update_button(
        &self,
        available: Option<&AvailableUpdate>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let checking = matches!(&self.about, Some(AboutState::Checking));

        match &self.about {
            Some(AboutState::Downloading { .. }) => mumo_button(
                "about-downloading",
                ButtonVariant::Outline,
                ButtonSize::Sm,
                &p,
            )
            .px(px(16.))
            .disabled(true)
            .child(ui_text!("settings.about.updates.downloading"))
            .into_any_element(),
            Some(AboutState::ReadyToInstall { staged, .. }) => {
                let staged = staged.clone();
                mumo_button(
                    "about-restart-update",
                    ButtonVariant::Default,
                    ButtonSize::Sm,
                    &p,
                )
                .px(px(16.))
                .child(ui_text!("settings.about.updates.restart_to_update"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.apply_staged_update(staged.clone(), cx);
                }))
                .into_any_element()
            }
            _ if available.is_some() => {
                let update = available.cloned().unwrap();
                if update.can_install_in_app() {
                    mumo_button(
                        "about-download-update",
                        ButtonVariant::Default,
                        ButtonSize::Sm,
                        &p,
                    )
                    .px(px(16.))
                    .child(icon(I::DownloadSimple, 15.))
                    .child(ui_text!("settings.about.updates.download_update"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.download_and_install_update(update.clone(), cx);
                    }))
                    .into_any_element()
                } else {
                    mumo_button(
                        "about-open-release",
                        ButtonVariant::Default,
                        ButtonSize::Sm,
                        &p,
                    )
                    .px(px(16.))
                    .child(ui_text!("settings.about.updates.release"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Err(error) = updater::open_release_page(&update) {
                            this.error(error, cx);
                        }
                    }))
                    .into_any_element()
                }
            }
            _ => mumo_button(
                "about-check-updates",
                ButtonVariant::Default,
                ButtonSize::Sm,
                &p,
            )
            .px(px(16.))
            .disabled(checking)
            .child(ui_text!("settings.about.check_updates"))
            .on_click(cx.listener(|this, _, _, cx| this.check_updates(cx)))
            .into_any_element(),
        }
    }

    fn about_update_section(&self, version: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let muted = rgb(p.muted_foreground.rgb());
        let build = mumo_core::app_info::build_number();
        let available = self.about_available_update();
        let description = self.about_update_description(version, available);
        let update_button = self.about_update_button(available, cx);
        let download_progress = match &self.about {
            Some(AboutState::Downloading {
                received, total, ..
            }) => Some((*received, *total)),
            _ => None,
        };

        parts::group_surface(&p)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        parts::group_row(&p, false)
                            .gap(px(14.))
                            .child(div().text_color(muted).child(icon(I::ArrowsClockwise, 18.)))
                            .child(parts::row_copy(
                                ui_text!("settings.about.updates"),
                                Some(&description),
                                &p,
                            ))
                            .child(update_button),
                    )
                    .when_some(download_progress, |col, (received, total)| {
                        let fraction =
                            (total > 0).then(|| (received as f32 / total as f32).min(1.0));
                        col.child(div().px(px(16.)).pb(px(12.)).child(
                            mumo_progress("about-update-progress", fraction, &p).height(5.),
                        ))
                    }),
            )
            .child(
                parts::group_row(&p, true)
                    .min_h(px(56.))
                    .gap(px(14.))
                    .child(div().text_color(muted).child(icon(I::GitCommit, 18.)))
                    .child(parts::row_copy(
                        ui_text!("settings.about.build_number.label"),
                        None,
                        &p,
                    ))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(muted)
                            .child(build.unwrap_or("—")),
                    )
                    .when_some(build, |row, build| {
                        row.child(with_tooltip(
                            mumo_icon_button(
                                "about-copy-version",
                                I::Copy,
                                ui_text!("settings.about.build_number.copy"),
                                ButtonSize::IconXs,
                                &p,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        build.to_owned(),
                                    ));
                                    this.status(
                                        ui_text!("settings.about.build_number.copied"),
                                        cx,
                                    );
                                },
                            )),
                            "about-copy-version-tip",
                            ui_text!("settings.about.build_number.copy"),
                            &p,
                        ))
                    }),
            )
            .into_any_element()
    }

    fn about_repository_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let muted = rgb(p.muted_foreground.rgb());
        let repository = mumo_core::app_info::repository_url();

        parts::group_surface(&p)
            .child(
                Button::new("about-open-repository")
                    .w_full()
                    .min_h(px(64.))
                    .min_w_0()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(15.))
                    .border_2()
                    .border_color(gpui_kit::transparent_black())
                    .cursor_pointer()
                    .hover(move |row| row.bg(hover_bg(&p)))
                    .focus_visible(move |row| row.border_color(rgb(p.ring.rgb())))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(14.))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(muted)
                                    .child(icon(I::GithubLogo, 18.)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .line_height(px(20.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("GitHub"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(16.))
                                            .text_color(muted)
                                            .child(ui_text!(
                                                "settings.about.repository_description"
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(muted)
                            .child(icon(I::ArrowUpRight, 16.)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Err(error) = open::that_detached(&repository) {
                            this.error(error.to_string(), cx);
                        }
                    })),
            )
            .into_any_element()
    }
}

fn about_header(version: &str, p: &ThemePalette) -> AnyElement {
    let muted = rgb(p.muted_foreground.rgb());
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(2.))
        .pt(px(4.))
        .pb(px(4.))
        .when_some(app_icon_image(), |header, image| {
            header.child(img(image).size(px(64.)).mb(px(6.)))
        })
        .child(
            div()
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Mumo"),
        )
        .child(
            div()
                .text_size(px(14.))
                .text_color(muted)
                .child(format!("Version {version}")),
        )
        .into_any_element()
}

fn about_footer(p: &ThemePalette) -> AnyElement {
    let muted = rgb(p.muted_foreground.rgb());
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .text_size(px(12.))
        .text_color(muted)
        .child(ui_text!("settings.about.made_with"))
        .child(
            div()
                .text_color(rgb(p.status.bad.color.rgb()))
                .child(icon_weighted(I::Heart, 14., PhosphorWeight::Fill)),
        )
        .child(ui_text!("settings.about.for_translators"))
        .into_any_element()
}
