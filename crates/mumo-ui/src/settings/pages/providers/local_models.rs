use std::sync::Arc;

use gpui_kit::{
    AnyElement, Context, Focusable as _, FontWeight, IntoElement, ParentElement, SharedString,
    Styled, Window, div, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{
    byok::managed_local::{self, format_size},
    paths::AppPaths,
    storage::SettingsFile,
};
use serde_json::{Value, json};
use tokio::runtime::Handle as TokioHandle;

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant,
        dialog::confirm_delete_dialog,
        local_models::{LocalModelHost, LocalModelsState, LocalPage},
        mumo_button, mumo_switch,
    },
    settings::{
        SettingsChange, SettingsEvent, SettingsView,
        parts::{
            back_button, empty_note, group_row, group_surface, row_copy, section_heading,
            settings_group, settings_subpage,
        },
    },
    turn_config::local_model_label,
};

impl LocalModelHost for SettingsView {
    fn local_state(&mut self) -> Option<&mut LocalModelsState> {
        self.local_models.as_mut()
    }

    fn local_runtime(&self) -> TokioHandle {
        self.runtime.clone()
    }

    fn local_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.error(message, cx);
    }

    fn local_paths(&self) -> &AppPaths {
        &self.paths
    }

    fn local_status(&mut self, message: String, cx: &mut Context<Self>) {
        self.status(message, cx);
    }

    fn local_model_installed(&mut self, id: &str, cx: &mut Context<Self>) -> std::io::Result<()> {
        let needs_translation_model = self
            .store
            .snapshot()
            .extra
            .get("roleModels")
            .and_then(|roles| roles.get("translate"))
            .and_then(Value::as_str)
            .is_none_or(str::is_empty);
        let assignment = if needs_translation_model {
            self.store.patch(|settings| {
                let roles = settings
                    .extra
                    .entry("roleModels".into())
                    .or_insert_with(|| json!({}));
                if let Some(map) = roles.as_object_mut() {
                    map.insert("translate".into(), json!(format!("mumo-local:{id}")));
                }
            })
        } else {
            Ok(())
        };
        cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
        cx.emit(SettingsEvent::Changed(SettingsChange::Models));
        assignment
    }

    fn navigate_local(&mut self, page: LocalPage, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = &mut self.local_models
            && !state.dialog_open()
        {
            state.navigate(page);
            if page == LocalPage::HuggingFace {
                state.repo_input.focus_handle(cx).focus(window, cx);
            }
            cx.notify();
        }
    }
}

impl SettingsView {
    pub(in crate::settings) fn open_local_models(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let loaded = match &mut self.local_models {
            Some(state) => state.reload(&self.paths),
            None => LocalModelsState::new(&self.paths, window, cx)
                .map(|state| self.local_models = Some(state)),
        };
        if let Err(error) = loaded {
            self.error(error, cx);
            return;
        }
        self.local_models_open = true;
        if let Some(state) = &mut self.local_models
            && !state.is_busy()
        {
            state.navigate(LocalPage::Library);
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(in crate::settings) fn close_local_models(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .local_models
            .as_ref()
            .is_some_and(LocalModelsState::is_busy)
        {
            return;
        }
        if let Some(state) = &mut self.local_models {
            self.local_models_open = state.page != LocalPage::Library;
            state.navigate(LocalPage::Library);
            state.deleting = None;
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(in crate::settings) fn remove_local_model(&mut self, id: String, cx: &mut Context<Self>) {
        let paths = Arc::new(self.paths.clone());
        let remove_id = id.clone();
        let task = self
            .runtime
            .spawn(async move { managed_local::local_model_remove(&paths, remove_id).await });
        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                let mut reload = Ok(());
                if let Some(state) = &mut this.local_models {
                    state.deleting = None;
                    reload = state.reload(&this.paths);
                }
                if result.is_ok() {
                    cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                    cx.emit(SettingsEvent::Changed(SettingsChange::Models));
                }
                match result.and(reload) {
                    Ok(()) => this.status(
                        ui_text!("settings.providers.remove_local_model.model_delete_done"),
                        cx,
                    ),
                    Err(err) => this.error(err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::settings) fn toggle_local_translation_only(
        &mut self,
        id: String,
        translation_only: bool,
        cx: &mut Context<Self>,
    ) {
        self.change(
            SettingsChange::Providers,
            move |settings| {
                let mut current: Vec<String> = settings
                    .extra
                    .get("localTranslationOnlyModelIds")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                current.retain(|entry| entry != &id);
                if translation_only {
                    current.push(id);
                }
                settings
                    .extra
                    .insert("localTranslationOnlyModelIds".into(), json!(current));
            },
            cx,
        );
    }

    pub(in crate::settings) fn local_models_subpage(
        &mut self,
        settings: &SettingsFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let Some(state) = &self.local_models else {
            return div().into_any_element();
        };

        let busy = state.is_busy();
        let scroll = state.scroll.clone();
        let installed = &state.installed;

        let title = state.page.title(ui_text!("settings.providers.local_llm"));
        let mut sections = vec![state.catalog(&p, window, cx)];
        if state.page == LocalPage::Library {
            let list_heading = section_heading().child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(ui_text!(
                                "settings.providers.local_models_subpage.add_model"
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(SharedString::from(ui_fmt!(
                                "settings.providers.model_count",
                                installed.len()
                            ))),
                    ),
            );
            let mut list_card = group_surface(&p);

            if installed.is_empty() {
                list_card = list_card.child(empty_note(
                    ui_text!("settings.providers.local_models_subpage.add_model_2"),
                    &p,
                ));
            } else {
                let local_trans_only: Vec<String> = settings
                    .extra
                    .get("localTranslationOnlyModelIds")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();

                for (index, model) in installed.iter().enumerate() {
                    let fixed_trans_only = model.profile.translation_only();
                    let is_trans_only =
                        fixed_trans_only || local_trans_only.iter().any(|x| x == &model.id);
                    let label = local_model_label(&model.file);
                    let desc = format!("{} · {}", model.repo, format_size(model.size));
                    let del_id = model.id.clone();
                    let del_label = label.clone();
                    let toggle_id = model.id.clone();

                    list_card = list_card.child(
                        group_row(&p, index > 0)
                            .child(row_copy(label, Some(&desc), &p))
                            .when(!fixed_trans_only, |row| {
                                row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.muted_foreground.rgb()))
                                            .child(ui_text!("common.translation_only")),
                                    )
                                    .child(
                                        mumo_switch(
                                            SharedString::from(format!("local-to-{index}")),
                                            is_trans_only,
                                            &p,
                                            self.scheme,
                                        )
                                        .disabled(busy)
                                        .accessibility_label(ui_text!(
                                            "settings.providers.local_models_subpage.translation"
                                        ))
                                        .on_toggle(
                                            cx.listener(move |this, &checked, _, cx| {
                                                this.toggle_local_translation_only(
                                                    toggle_id.clone(),
                                                    checked,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    ),
                            )
                            })
                            .child(crate::components::with_tooltip(
                                mumo_button(
                                    SharedString::from(format!("local-del-{index}")),
                                    ButtonVariant::Destructive,
                                    ButtonSize::Icon,
                                    &p,
                                )
                                .accessibility_label(ui_text!("common.delete"))
                                .child(icon(I::Trash, 16.))
                                .disabled(busy)
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if let Some(st) = &mut this.local_models {
                                            st.deleting = Some((del_id.clone(), del_label.clone()));
                                            cx.notify();
                                        }
                                    },
                                )),
                                SharedString::from(format!("local-del-tip-{index}")),
                                ui_text!("common.delete"),
                                &p,
                            )),
                    );
                }
            }
            sections.push(settings_group(list_heading, list_card).into_any_element());
        }
        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(back_button(
                "local-back",
                busy,
                &p,
                cx.listener(|this, _, window, cx| this.close_local_models(window, cx)),
            ))
            .child(
                div()
                    .w(px(32.))
                    .h(px(32.))
                    .rounded(px(10.))
                    .bg(rgb(p.muted.rgb()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(I::HardDrives, 17.)),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .into_any_element();

        settings_subpage("local-models-subpage", header, &scroll, sections, None).into_any_element()
    }

    pub(in crate::settings) fn local_model_confirmation(
        &self,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.local_models.as_ref()?;
        if state.dialog_open() {
            return state.download_dialog(&self.paths, &self.palette, self.scheme, cx);
        }
        let (del_id, del_name) = state.deleting.clone()?;
        let busy = state.is_busy();
        let p = self.palette;
        let scheme = self.scheme;
        Some(confirm_delete_dialog(
            "local-delete-confirm",
            true,
            ui_text!("settings.providers.local_model_confirmation.model_delete"),
            ui_fmt!(
                "settings.providers.local_model_confirmation.delete",
                del_name = del_name
            ),
            ui_text!("common.delete"),
            busy,
            &p,
            scheme,
            cx.listener(|this, _, _, cx| {
                if let Some(st) = &mut this.local_models {
                    st.deleting = None;
                    cx.notify();
                }
            }),
            cx.listener(move |this, _, _, cx| {
                this.remove_local_model(del_id.clone(), cx);
            }),
        ))
    }
}
