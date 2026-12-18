use crate::components::button::ButtonLabelExt as _;
use crate::components::dialog::confirm_delete_dialog;
use crate::typography::{TextRole, TextRoleExt};

use super::marketplace::ImportDialog;
use super::{cards::native_side, *};
use crate::components::mumo_segmented;
use gpui_kit::base::input::InputAccessibility;

impl SettingsView {
    pub(in crate::settings) fn import_theme_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = &mut self.appearance else {
            return;
        };
        let request = Uuid::new_v4();
        state.import_dialog = Some(ImportDialog::File(request));
        cx.notify();
        let (reading, selected) = tokio::sync::oneshot::channel();
        let task = self.runtime.spawn_blocking(move || {
            let path = rfd::FileDialog::new()
                .add_filter(
                    ui_text!("settings.appearance.theme_import.theme_file"),
                    &["json", "jsonc"],
                )
                .pick_file()?;
            let _ = reading.send(());
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("theme.json")
                .to_owned();
            let parsed = match fs::read_to_string(&path) {
                Ok(text) => parse_theme(&text, Some(&file_name)),
                Err(err) => Err(ui_fmt!(
                    "settings.appearance.theme_import.file_error",
                    err = err
                )),
            };
            Some((file_name, parsed))
        });
        cx.spawn_in(window, async move |weak, cx| {
            if selected.await.is_ok() {
                let _ = weak.update_in(cx, |this, _, cx| {
                    if let Some(state) = &mut this.appearance
                        && matches!(state.import_dialog, Some(ImportDialog::File(id)) if id == request)
                    {
                        state.import_dialog = Some(ImportDialog::Reading(request));
                        cx.notify();
                    }
                });
            }
            let result = task.await;
            let _ = weak.update_in(cx, |this, window, cx| {
                let Some(state) = &mut this.appearance else {
                    return;
                };
                if !matches!(state.import_dialog, Some(ImportDialog::File(id) | ImportDialog::Reading(id)) if id == request) {
                    return;
                }
                state.clear_import();
                match result {
                    Ok(Some((_, Ok(imported)))) => {
                        this.open_theme_editor(
                            None,
                            ui_text!("settings.appearance.theme_import.action")
                                .into(),
                            ui_text!("common.add"),
                            imported.theme,
                            window,
                            cx,
                        );
                    }
                    Ok(Some((file_name, Err(err)))) => {
                        this.error(
                            format!(
                                "{}\n{}",
                                ui_fmt!(
                                    "settings.appearance.customization.load_error",
                                    file_name = file_name
                                ),
                                err
                            ),
                            cx,
                        );
                    }
                    Ok(None) => cx.notify(),
                    Err(err) => this.error(
                        ui_fmt!("settings.appearance.theme_import.file_error",
                            err = err
                        ),
                        cx,
                    ),
                }
            });
        })
        .detach();
    }

    pub(in crate::settings) fn open_theme_editor(
        &mut self,
        editing_id: Option<String>,
        title: String,
        save_label: &'static str,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name_input = cx.new(|cx| {
            let label = ui_text!("settings.appearance.theme_editor.theme");
            let mut field = InputState::new(window, cx)
                .placeholder(label)
                .default_value(theme.name.clone());
            field.set_accessibility(
                InputAccessibility::new(Some(gpui_kit::Role::TextInput))
                    .with_label(Some(label.into())),
            );
            field
        });
        name_input.focus_handle(cx).focus(window, cx);
        let color_side = native_side(&theme).unwrap_or(self.scheme);
        let colors = ThemeColorInputs::new(&theme, window, cx);
        if let Some(st) = &mut self.appearance {
            st.editor = Some(ThemeEditorDraft {
                editing_id,
                title,
                save_label,
                theme,
                name_input,
                color_side,
                colors,
                scroll: ScrollHandle::new(),
            });
        }
        cx.notify();
    }

    pub(in crate::settings) fn save_theme_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = self.store.snapshot();
        let Some(draft) = self.appearance.as_ref().and_then(|st| st.editor.as_ref()) else {
            return;
        };
        let clean_name = draft.name_input.read(cx).value().trim().to_owned();
        if clean_name.is_empty() {
            self.field_error(
                draft.name_input.clone(),
                draft.scroll.clone(),
                ui_text!("settings.appearance.theme_validation.theme_input_required"),
                window,
                cx,
            );
            return;
        }
        let duplicate = all_themes(&settings).iter().any(|t| {
            draft.editing_id.as_deref() != Some(t.id.as_str())
                && t.name.trim().eq_ignore_ascii_case(&clean_name)
        });
        if duplicate {
            self.field_error(
                draft.name_input.clone(),
                draft.scroll.clone(),
                ui_text!("settings.appearance.theme_validation.name_theme"),
                window,
                cx,
            );
            return;
        }

        let editing_id = draft.editing_id.clone();
        let mut saved_theme = draft.theme.clone();
        for side in [ColorScheme::Light, ColorScheme::Dark] {
            match draft.colors.colors(side, true, cx) {
                Ok(colors) => match side {
                    ColorScheme::Light => saved_theme.light_overrides.extend(colors),
                    ColorScheme::Dark => saved_theme.dark_overrides.extend(colors),
                },
                Err((label, field)) => {
                    let scroll = draft.scroll.clone();
                    if let Some(ed) = self.appearance.as_mut().and_then(|st| st.editor.as_mut()) {
                        ed.color_side = side;
                    }
                    self.field_error(
                        field,
                        scroll,
                        ui_fmt!("settings.appearance.colors.invalid", label = label),
                        window,
                        cx,
                    );
                    return;
                }
            }
        }
        saved_theme.name = clean_name;
        if let Some(id) = editing_id.clone() {
            saved_theme.id = id;
        } else {
            saved_theme.id = format!("custom-{}", Uuid::new_v4());
        }

        let new_id = saved_theme.id.clone();
        if !self.change(
            SettingsChange::Theme,
            move |settings| {
                let mut customs = custom_themes(settings);
                if let Some(id) = &editing_id
                    && let Some(slot) = customs.iter_mut().find(|t| &t.id == id)
                {
                    *slot = saved_theme.clone();
                } else {
                    customs.push(saved_theme.clone());
                    settings
                        .extra
                        .insert("themeId".into(), Value::String(new_id.clone()));
                }
                if let Ok(val) = serde_json::to_value(customs) {
                    settings.extra.insert("customThemes".into(), val);
                }
            },
            cx,
        ) {
            return;
        }
        if let Some(st) = &mut self.appearance {
            st.editor = None;
        }
        self.status(
            ui_text!("settings.appearance.theme_validation.theme_save_done"),
            cx,
        );
        cx.notify();
    }

    pub(in crate::settings) fn theme_confirmation(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let (del_id, del_name) = self.appearance.as_ref()?.deleting_theme.clone()?;
        let p = self.palette;
        let scheme = self.scheme;
        Some(confirm_delete_dialog(
            "delete-theme-confirm",
            true,
            ui_text!("settings.appearance.theme_confirmation.theme_delete"),
            ui_fmt!(
                "settings.appearance.theme_confirmation.delete",
                del_name = del_name
            ),
            ui_text!("common.delete"),
            false,
            &p,
            scheme,
            cx.listener(|this, _, _, cx| {
                if let Some(s) = &mut this.appearance {
                    s.deleting_theme = None;
                    cx.notify();
                }
            }),
            cx.listener(move |this, _, _, cx| {
                let id = del_id.clone();
                if this.change(
                    SettingsChange::Theme,
                    move |settings| {
                        let customs: Vec<Theme> = custom_themes(settings)
                            .into_iter()
                            .filter(|t| t.id != id)
                            .collect();
                        let pack = marketplace_pack_id(&id);
                        let remaining = customs
                            .iter()
                            .filter(|theme| {
                                pack.is_some() && marketplace_pack_id(&theme.id) == pack
                            })
                            .collect::<Vec<_>>();
                        if let Some((options, pack)) = settings
                            .extra
                            .get_mut(MARKETPLACE_OPTIONS)
                            .and_then(Value::as_object_mut)
                            .zip(pack)
                        {
                            if remaining.is_empty() {
                                options.remove(pack);
                            } else if let Some(entry) =
                                options.get_mut(pack).and_then(Value::as_object_mut)
                            {
                                for side in ["light", "dark"] {
                                    if entry.get(side).and_then(Value::as_str) == Some(id.as_str())
                                    {
                                        entry.remove(side);
                                    }
                                }
                            }
                        }
                        if settings.extra.get("themeId").and_then(Value::as_str)
                            == Some(id.as_str())
                        {
                            let fallback = remaining
                                .first()
                                .map_or(DEFAULT_THEME_ID, |theme| theme.id.as_str());
                            settings.extra.insert("themeId".into(), json!(fallback));
                        }
                        settings.extra.insert("customThemes".into(), json!(customs));
                    },
                    cx,
                ) && let Some(s) = &mut this.appearance
                {
                    s.deleting_theme = None;
                    this.stop_deleted_preview(&del_id, cx);
                }
                cx.notify();
            }),
        ))
    }

    pub(super) fn theme_editor_subpage(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(st) = &self.appearance else {
            return div().into_any_element();
        };
        let Some(ed) = &st.editor else {
            return div().into_any_element();
        };

        let side = ed.color_side;
        let mut preview = ed.theme.clone();
        let edits = ed.colors.colors(side, false, cx).unwrap_or_default();
        match side {
            ColorScheme::Light => preview.light_overrides.extend(edits),
            ColorScheme::Dark => preview.dark_overrides.extend(edits),
        }
        let preview = preview.palette(side);
        let mut body: Vec<AnyElement> = Vec::new();
        body.push(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field_label(
                    ui_text!("settings.appearance.theme_editor.theme"),
                    &p,
                ))
                .child(self.validation.decorate(
                    input_shell(&p, Input::new(&ed.name_input)),
                    &ed.name_input,
                    &p,
                ))
                .into_any_element(),
        );

        let mut groups = ed.colors.render(side, &preview, &p, cx).into_iter();
        body.push(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .pt(px(6.))
                .child(
                    div().flex().child(
                        mumo_segmented(
                            "theme-edit-side",
                            [
                                ui_text!("settings.appearance.light"),
                                ui_text!("settings.appearance.dark"),
                            ],
                            usize::from(side.is_dark()),
                            &p,
                        )
                        .on_select(cx.listener(|this, &index, _, cx| {
                            if let Some(editor) = this
                                .appearance
                                .as_mut()
                                .and_then(|state| state.editor.as_mut())
                            {
                                editor.color_side = if index == 0 {
                                    ColorScheme::Light
                                } else {
                                    ColorScheme::Dark
                                };
                                cx.notify();
                            }
                        })),
                    ),
                )
                .children(groups.next())
                .into_any_element(),
        );
        body.extend(groups);

        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(back_button(
                "theme-ed-back",
                false,
                &p,
                cx.listener(|this, _, window, cx| this.back(window, cx)),
            ))
            .child(
                div()
                    .text_role(TextRole::InteractiveItem)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(SharedString::from(ed.title.clone())),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .child(
                mumo_button(
                    "theme-ed-copy-json",
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    &p,
                )
                .text_label(
                    if self
                        .appearance
                        .as_ref()
                        .and_then(|state| state.copied_theme_id.as_deref())
                        == Some(ed.theme.id.as_str())
                    {
                        ui_text!("common.copied")
                    } else {
                        ui_text!("settings.appearance.customization.json_copy")
                    },
                )
                .on_click(cx.listener({
                    let theme = ed.theme.clone();
                    move |this, _, _, cx| this.copy_theme_json(&theme, cx)
                })),
            )
            .child(
                mumo_button(
                    "theme-ed-cancel",
                    ButtonVariant::Ghost,
                    ButtonSize::Default,
                    &p,
                )
                .text_label(ui_text!("common.cancel"))
                .on_click(cx.listener(|this, _, window, cx| this.back(window, cx))),
            )
            .child(
                mumo_button(
                    "theme-ed-save",
                    ButtonVariant::Default,
                    ButtonSize::Default,
                    &p,
                )
                .text_label(ed.save_label)
                .on_click(cx.listener(|this, _, window, cx| this.save_theme_editor(window, cx))),
            )
            .into_any_element();

        settings_subpage(
            "theme-editor-subpage",
            header,
            &ed.scroll,
            body,
            Some(footer),
            Some(self.field_toast(cx)),
        )
    }
}
