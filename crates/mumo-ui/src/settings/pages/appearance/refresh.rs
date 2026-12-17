use super::{cards::native_side, marketplace::theme_loading, *};
use crate::typography::{TextRole, TextRoleExt};
use crate::{
    components::{DialogSize, mumo_dialog},
    settings::SettingsEvent,
};
use mumo_core::theme::marketplace::Registry;

pub(super) struct ThemeRefresh {
    request: Uuid,
    previous: Theme,
    task: tokio::task::AbortHandle,
}

pub(super) struct ThemePreview {
    previous: Theme,
    candidate: Theme,
    scheme: ColorScheme,
}

impl SettingsView {
    pub(super) fn preview_theme(
        &mut self,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = &mut self.appearance else {
            return;
        };
        if state.refresh.is_some() {
            return;
        }
        if marketplace_pack_id(&theme.id).is_none() {
            state.preview = Some(ThemePreview {
                scheme: native_side(&theme).unwrap_or_else(|| {
                    crate::workspace::color_scheme(&self.store.snapshot(), window.appearance())
                }),
                previous: theme.clone(),
                candidate: theme,
            });
            self.close(window, cx);
            cx.emit(SettingsEvent::ThemePreviewChanged);
            cx.notify();
            return;
        }
        let request = Uuid::new_v4();
        let id = theme.id.clone();
        let task = self
            .runtime
            .spawn(async move { Registry::new()?.refresh_variant(&id).await });
        state.refresh = Some(ThemeRefresh {
            request,
            previous: theme,
            task: task.abort_handle(),
        });
        cx.spawn_in(window, async move |weak, cx| {
            let result = task.await.ok().and_then(Result::ok);
            let _ = weak.update_in(cx, |this, window, cx| {
                let Some(state) = this.appearance.as_mut() else {
                    return;
                };
                if state
                    .refresh
                    .as_ref()
                    .is_none_or(|pending| pending.request != request)
                {
                    return;
                }
                let Some(pending) = state.refresh.take() else {
                    return;
                };
                if let Some(fresh) = result {
                    let candidate = updated_colors(&pending.previous, fresh);
                    let scheme = native_side(&candidate).unwrap_or_else(|| {
                        crate::workspace::color_scheme(&this.store.snapshot(), window.appearance())
                    });
                    state.preview = Some(ThemePreview {
                        previous: pending.previous,
                        candidate,
                        scheme,
                    });
                    this.close(window, cx);
                    cx.emit(SettingsEvent::ThemePreviewChanged);
                } else {
                    this.error(ui_text!("settings.appearance.refresh_error"), cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::settings) fn cancel_theme_refresh(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(pending) = self
            .appearance
            .as_mut()
            .and_then(|state| state.refresh.take())
        else {
            return false;
        };
        pending.task.abort();
        cx.notify();
        true
    }

    pub(crate) fn theme_preview_palette(&self) -> Option<(ColorScheme, ThemePalette)> {
        let preview = self.appearance.as_ref()?.preview.as_ref()?;
        Some((preview.scheme, preview.candidate.palette(preview.scheme)))
    }

    pub(super) fn stop_deleted_preview(&mut self, id: &str, cx: &mut Context<Self>) {
        if self
            .appearance
            .as_ref()
            .and_then(|state| state.preview.as_ref())
            .is_some_and(|preview| preview.candidate.id == id)
        {
            self.stop_theme_preview(cx);
        }
    }

    pub(super) fn stop_theme_preview(&mut self, cx: &mut Context<Self>) {
        if self
            .appearance
            .as_mut()
            .is_some_and(|state| state.preview.take().is_some())
        {
            cx.emit(SettingsEvent::ThemePreviewChanged);
            cx.notify();
        }
    }

    fn apply_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = self
            .appearance
            .as_ref()
            .and_then(|state| state.preview.as_ref())
        else {
            return;
        };
        let previous = preview.previous.clone();
        let candidate = preview.candidate.clone();
        let side = preview.scheme;
        let mut applied = false;
        if self.change(
            SettingsChange::Theme,
            |settings| {
                if preset(&candidate.id).is_some() {
                    choose_theme(settings, &candidate.id, Some(side), window.appearance());
                    applied = true;
                    return;
                }
                let mut themes = custom_themes(settings);
                if let Some(slot) = themes.iter_mut().find(|theme| **theme == previous) {
                    let id = candidate.id.clone();
                    *slot = candidate;
                    settings.extra.insert("customThemes".into(), json!(themes));
                    choose_theme(settings, &id, Some(side), window.appearance());
                    applied = true;
                }
            },
            cx,
        ) {
            self.stop_theme_preview(cx);
            if applied {
                self.status(ui_text!("settings.appearance.refresh_applied"), cx);
            } else {
                self.open(crate::settings::SettingsSection::Appearance, window, cx);
                self.open_theme_page(window, cx);
                self.error(ui_text!("settings.appearance.refresh_conflict"), cx);
            }
        } else if !self.is_open() {
            self.open(crate::settings::SettingsSection::Appearance, window, cx);
            self.open_theme_page(window, cx);
        }
    }

    pub(crate) fn theme_preview_banner(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let preview = self.appearance.as_ref()?.preview.as_ref()?;
        let p = &self.palette;
        let title = ui_fmt!(
            "settings.appearance.preview_active",
            name = preview.candidate.name
        );
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .flex_shrink_0()
                .px(px(16.))
                .py(px(6.))
                .bg(rgb(p.card.rgb()))
                .text_color(rgb(p.card_foreground.rgb()))
                .border_b_1()
                .border_color(surface_border(p))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .gap(px(8.))
                        .child(div().flex_shrink_0().child(icon(I::Eye, 16.)))
                        .child(div().truncate().text_role(TextRole::Secondary).child(title)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            mumo_button(
                                "theme-preview-cancel",
                                ButtonVariant::Ghost,
                                ButtonSize::Sm,
                                p,
                            )
                            .accessibility_label(ui_text!("common.cancel"))
                            .child(ui_text!("common.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| this.stop_theme_preview(cx))),
                        )
                        .child(
                            mumo_button(
                                "theme-preview-apply",
                                ButtonVariant::Default,
                                ButtonSize::Sm,
                                p,
                            )
                            .accessibility_label(ui_text!("settings.appearance.apply"))
                            .child(ui_text!("settings.appearance.apply"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.apply_preview(window, cx)),
                            ),
                        ),
                )
                .into_any_element(),
        )
    }

    pub(in crate::settings) fn theme_refresh_dialog(
        &self,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        self.appearance.as_ref()?.refresh.as_ref()?;
        let p = &self.palette;
        let body = div()
            .flex()
            .flex_col()
            .p(px(16.))
            .child(theme_loading(
                ui_text!("settings.appearance.refresh_loading"),
                p,
                cx,
            ))
            .child(
                div().flex().justify_end().child(
                    mumo_button(
                        "theme-refresh-cancel",
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        p,
                    )
                    .accessibility_label(ui_text!("common.cancel"))
                    .child(ui_text!("common.cancel"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cancel_theme_refresh(cx);
                    })),
                ),
            );
        Some(
            mumo_dialog(
                "theme-refresh",
                true,
                DialogSize::Center,
                p,
                self.scheme,
                body,
            )
            .max_width(340.)
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.cancel_theme_refresh(cx);
            }))
            .into_any_element(),
        )
    }
}

fn updated_colors(previous: &Theme, fresh: Theme) -> Theme {
    let mut updated = previous.clone();
    updated.light = fresh.light;
    updated.dark = fresh.dark;
    updated
}
