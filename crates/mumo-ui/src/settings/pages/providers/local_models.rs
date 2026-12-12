use crate::components::dialog::confirm_delete_dialog;

use std::sync::Arc;

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, Focusable as _, FontWeight, InteractiveElement,
    IntoElement, ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Window,
    base::input::{Input, InputEvent, InputState},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    byok::managed_local::{self, InstalledModel, Progress, Repository, Variant},
    paths::AppPaths,
    storage::SettingsFile,
};
use serde_json::{Value, json};
use tokio::runtime::Handle as TokioHandle;
use uuid::Uuid;

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{ButtonSize, ButtonVariant, mumo_button, mumo_progress, mumo_switch},
    motion::rgba_alpha,
    turn_config::local_model_label,
};

use crate::settings::{
    SettingsChange, SettingsEvent, SettingsView,
    parts::{
        back_button, empty_note, field_label, group_row, group_surface, input_shell, row_copy,
        section_heading, settings_group, settings_subpage,
    },
};

pub(in crate::settings) struct LocalModelsState {
    pub(in crate::settings) repo_input: Entity<InputState>,
    pub(in crate::settings) installed: Vec<InstalledModel>,
    pub(in crate::settings) repository: Option<Repository>,
    pub(in crate::settings) selected_variant: Option<String>,
    pub(in crate::settings) inspecting: bool,
    pub(in crate::settings) downloading: Option<ActiveDownload>,
    pub(in crate::settings) deleting: Option<(String, String)>,
    pub(in crate::settings) scroll: ScrollHandle,
}

pub(in crate::settings) struct ActiveDownload {
    pub(in crate::settings) id: Uuid,
    pub(in crate::settings) file: String,
    pub(in crate::settings) phase: &'static str,
    pub(in crate::settings) received: u64,
    pub(in crate::settings) total: u64,
}

impl LocalModelsState {
    pub(in crate::settings) fn new(
        paths: &AppPaths,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Self {
        let repo_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(ui_text!("settings.providers.new.placeholder"))
        });
        cx.subscribe_in(
            &repo_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && !state.read(cx).is_composing()
                {
                    this.inspect_local_repo(cx);
                }
            },
        )
        .detach();
        let installed = managed_local::local_models_list(paths).unwrap_or_default();
        Self {
            repo_input,
            installed,
            repository: None,
            selected_variant: None,
            inspecting: false,
            downloading: None,
            deleting: None,
            scroll: ScrollHandle::new(),
        }
    }

    pub(in crate::settings) fn reload(&mut self, paths: &AppPaths) {
        self.installed = managed_local::local_models_list(paths).unwrap_or_default();
    }
}

pub(in crate::settings) fn installed_count(paths: &AppPaths) -> usize {
    managed_local::local_models_list(paths).map_or(0, |list| list.len())
}

fn format_bytes(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= GIB {
        format!("{:.2} GB", bytes as f64 / GIB)
    } else {
        format!("{:.0} MB", (bytes as f64 / MIB).max(1.0))
    }
}

impl SettingsView {
    pub(in crate::settings) fn open_local_models(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.local_models.is_none() {
            self.local_models = Some(LocalModelsState::new(&self.paths, window, cx));
        } else if let Some(state) = &mut self.local_models {
            state.reload(&self.paths);
        }
        self.local_models_open = true;
        if let Some(state) = &self.local_models {
            state.repo_input.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    pub(in crate::settings) fn close_local_models(&mut self, cx: &mut Context<Self>) {
        self.local_models_open = false;
        if let Some(state) = &mut self.local_models {
            state.deleting = None;
        }
        cx.notify();
    }

    pub(in crate::settings) fn inspect_local_repo(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &mut self.local_models else {
            return;
        };
        if state.inspecting || state.downloading.is_some() {
            return;
        }
        let repo = state.repo_input.read(cx).value().trim().to_owned();
        if repo.is_empty() {
            self.error(
                ui_text!("settings.providers.inspect_local_repo.input_required"),
                cx,
            );
            return;
        }
        state.inspecting = true;
        state.repository = None;
        state.selected_variant = None;
        cx.notify();

        let runtime: TokioHandle = self.runtime.clone();
        let task = runtime.spawn(async move { managed_local::local_model_variants(repo).await });
        cx.spawn(async move |weak, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                if let Some(state) = &mut this.local_models {
                    state.inspecting = false;
                    match result {
                        Ok(repository) => {
                            state.selected_variant = repository
                                .variants
                                .first()
                                .map(|variant| variant.file.clone());
                            state.repository = Some(repository);
                        }
                        Err(err) => this.error(err, cx),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::settings) fn start_local_download(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &mut self.local_models else {
            return;
        };
        if state.downloading.is_some() || state.inspecting {
            return;
        }
        let Some((repo_id, revision)) = state
            .repository
            .as_ref()
            .map(|r| (r.repo.clone(), r.revision.clone()))
        else {
            return;
        };
        let Some(file) = state.selected_variant.clone() else {
            return;
        };

        let id = Uuid::new_v4();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Progress>();
        state.downloading = Some(ActiveDownload {
            id,
            file: file.clone(),
            phase: "downloading",
            received: 0,
            total: 0,
        });
        cx.notify();

        let paths = Arc::new(self.paths.clone());
        let file_name = file.clone();
        let task = self.runtime.spawn(async move {
            managed_local::local_model_install(&paths, id, repo_id, revision, file_name, tx).await
        });

        cx.spawn(async move |weak, cx| {
            while let Some(progress) = rx.recv().await {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(state) = &mut this.local_models
                        && let Some(active) = &mut state.downloading
                    {
                        active.phase = progress.phase;
                        active.received = progress.received;
                        active.total = progress.total;
                        cx.notify();
                    }
                });
            }
            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                let paths = this.paths.clone();
                match result {
                    Ok(Some(installed)) => {
                        let model_ref = format!("mumo-local:{}", installed.id);
                        let label = local_model_label(&installed.file);
                        // Auto-assign translate role if unset so local LLM works immediately.
                        let should_assign_translate = this
                            .store
                            .snapshot()
                            .extra
                            .get("roleModels")
                            .and_then(|roles| roles.get("translate"))
                            .and_then(Value::as_str)
                            .is_none_or(str::is_empty);
                        if should_assign_translate {
                            let _ = this.store.patch(|settings| {
                                let entry = settings
                                    .extra
                                    .entry("roleModels".to_owned())
                                    .or_insert_with(|| json!({}));
                                if let Some(map) = entry.as_object_mut() {
                                    map.insert(
                                        "translate".into(),
                                        Value::String(model_ref.clone()),
                                    );
                                }
                            });
                        }
                        if let Some(state) = &mut this.local_models {
                            state.downloading = None;
                            state.repository = None;
                            state.selected_variant = None;
                            state.reload(&paths);
                        }
                        this.status(
                            ui_fmt!("settings.providers.start_local_download.add_done",
                                label = label
                            ),
                            cx,
                        );
                        cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                        cx.emit(SettingsEvent::Changed(SettingsChange::Models));
                    }
                    Ok(None) => {
                        if let Some(state) = &mut this.local_models {
                            state.downloading = None;
                        }
                        this.status(ui_text!("settings.providers.start_local_download.done"), cx);
                    }
                    Err(err) => {
                        if let Some(state) = &mut this.local_models {
                            state.downloading = None;
                        }
                        this.error(err, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::settings) fn cancel_local_download(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = &self.local_models
            && let Some(active) = &state.downloading
        {
            let _ = managed_local::local_model_cancel(active.id);
        }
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
                let paths = this.paths.clone();
                if let Some(state) = &mut this.local_models {
                    state.deleting = None;
                    state.reload(&paths);
                }
                match result {
                    Ok(()) => {
                        this.status(
                            ui_text!("settings.providers.remove_local_model.model_delete_done"),
                            cx,
                        );
                        cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
                        cx.emit(SettingsEvent::Changed(SettingsChange::Models));
                    }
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
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let Some(state) = &self.local_models else {
            return div().into_any_element();
        };

        let busy = state.inspecting || state.downloading.is_some();
        let scroll = state.scroll.clone();
        let installed = &state.installed;
        let mut sections: Vec<AnyElement> = Vec::new();

        // 1. Add HuggingFace GGUF model section
        let add_heading = section_heading().child(row_copy(
            ui_text!("settings.providers.local_models_subpage.model_add"),
            Some(ui_text!("settings.providers.local_models_subpage.gguf_add")),
            &p,
        ));

        let mut add_body = div().flex().flex_col().gap(px(12.)).p(px(16.));
        add_body = add_body
            .child(field_label(
                ui_text!("settings.providers.local_models_subpage.field_label"),
                &p,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(input_shell(&p, Input::new(&state.repo_input))),
                    )
                    .child(
                        mumo_button(
                            "local-inspect",
                            ButtonVariant::Secondary,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(busy)
                        .child(if state.inspecting {
                            ui_text!("settings.providers.local_models_subpage.label")
                        } else {
                            ui_text!("settings.providers.local_models_subpage.model")
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.inspect_local_repo(cx))),
                    ),
            );

        if let Some(repo) = &state.repository {
            let mut variant_list = div().flex().flex_col().gap(px(6.));
            for (index, variant) in repo.variants.iter().enumerate() {
                let file = variant.file.clone();
                let selected = state.selected_variant.as_deref() == Some(file.as_str());
                variant_list = variant_list.child(variant_row(
                    index,
                    variant,
                    selected,
                    busy,
                    &p,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(st) = &mut this.local_models {
                            st.selected_variant = Some(file.clone());
                            cx.notify();
                        }
                    }),
                ));
            }
            add_body = add_body
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.muted_foreground.rgb()))
                        .child(SharedString::from(ui_fmt!("settings.providers.local_models_subpage.file",
                            repo.repo,
                            repo.variants.len()
                        ))),
                )
                .child(variant_list)
                .child(
                    div().flex().justify_end().child(
                        mumo_button(
                            "local-install",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .disabled(busy || state.selected_variant.is_none())
                        .child(ui_text!("settings.providers.local_models_subpage.add"))
                        .on_click(cx.listener(|this, _, _, cx| this.start_local_download(cx))),
                    ),
                );
        }

        if let Some(active) = &state.downloading {
            let frac = if active.total > 0 {
                Some((active.received as f32 / active.total as f32).clamp(0.0, 1.0))
            } else {
                None
            };
            let phase_label = match active.phase {
                "verifying" => ui_text!("settings.providers.local_models_subpage.label_2"),
                "downloading" => ui_text!("settings.providers.local_models_subpage.label_3"),
                other => other,
            };
            let status_text = if active.total > 0 {
                format!(
                    "{}・{} ({} / {})",
                    local_model_label(&active.file),
                    phase_label,
                    format_bytes(active.received),
                    format_bytes(active.total)
                )
            } else {
                format!("{}・{}", local_model_label(&active.file), phase_label)
            };
            add_body = add_body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(12.))
                    .rounded(px(12.))
                    .bg(rgba_alpha(p.muted, 0.7))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .child(SharedString::from(status_text)),
                            )
                            .child(
                                mumo_button(
                                    "local-cancel",
                                    ButtonVariant::Ghost,
                                    ButtonSize::Default,
                                    &p,
                                )
                                .child(ui_text!("common.cancel"))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.cancel_local_download(cx)),
                                ),
                            ),
                    )
                    .child(mumo_progress("local-dl-progress", frac, &p)),
            );
        }

        sections.push(
            settings_group(add_heading, group_surface(&p).child(add_body)).into_any_element(),
        );

        // 2. Installed local models section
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
                        .child(SharedString::from(ui_fmt!("settings.providers.model_count",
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
                let desc = format!("{} · {}", model.repo, format_bytes(model.size));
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

        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(back_button(
                "local-back",
                busy,
                &p,
                cx.listener(|this, _, _, cx| this.close_local_models(cx)),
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
                    .child(ui_text!("settings.providers.local_llm")),
            )
            .into_any_element();

        settings_subpage("local-models-subpage", header, &scroll, sections, None).into_any_element()
    }

    pub(in crate::settings) fn local_model_confirmation(
        &self,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.local_models.as_ref()?;
        let (del_id, del_name) = state.deleting.clone()?;
        let busy = state.inspecting || state.downloading.is_some();
        let p = self.palette;
        let scheme = self.scheme;
        Some(confirm_delete_dialog(
            "local-delete-confirm",
            true,
            ui_text!("settings.providers.local_model_confirmation.model_delete"),
            ui_fmt!("settings.providers.local_model_confirmation.delete",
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

fn variant_row(
    index: usize,
    variant: &Variant,
    selected: bool,
    disabled: bool,
    palette: &mumo_core::theme::ThemePalette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    let label = local_model_label(&variant.file);
    let size = format_bytes(variant.size);
    div()
        .id(("local-variant", index))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .px(px(12.))
        .py(px(9.))
        .rounded(px(12.))
        .border_1()
        .border_color(if selected {
            rgb(palette.primary.rgb())
        } else {
            rgb(palette.border.rgb())
        })
        .bg(if selected {
            rgba_alpha(palette.primary, 0.10)
        } else {
            rgba_alpha(palette.card, 0.6)
        })
        .cursor_pointer()
        .when(!disabled, |row| row.on_click(on_click))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .child(SharedString::from(label)),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(rgb(palette.muted_foreground.rgb()))
                .child(SharedString::from(size)),
        )
        .into_any_element()
}
