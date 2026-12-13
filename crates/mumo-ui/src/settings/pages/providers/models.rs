use super::*;
use gpui_kit::{
    AvailableSpace, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Style, canvas, point, size,
};
use std::{ops::Range, rc::Rc};

const MODEL_ROW_HEIGHT: f32 = 70.0;
const MODEL_OVERSCAN: usize = 2;

pub(super) struct ModelCatalog {
    rows: Rc<[ModelRow]>,
    query: String,
    matches: Rc<[usize]>,
    flags: Rc<ModelFlags>,
}

struct ModelRow {
    id: SharedString,
    name: SharedString,
    element_id: SharedString,
    enable_label: SharedString,
    search_id: String,
    search_name: String,
    usable: bool,
    opt_in: bool,
    manual: bool,
}

struct ModelFlags {
    enabled: HashSet<String>,
    disabled: HashSet<String>,
}

impl ModelFlags {
    fn new(provider: &ProviderFile) -> Self {
        let ids = |key| str_array(provider.extra.get(key)).into_iter().collect();
        Self {
            enabled: ids("enabledModelIds"),
            disabled: ids("disabledModelIds"),
        }
    }

    fn enabled(&self, row: &ModelRow) -> bool {
        row.usable
            && if row.opt_in {
                self.enabled.contains(row.id.as_ref())
            } else {
                !self.disabled.contains(row.id.as_ref())
            }
    }
}

impl ModelCatalog {
    pub(super) fn new(provider: &ProviderFile, initial_enabled: &HashMap<String, bool>) -> Self {
        let flags = ModelFlags::new(provider);
        let mut rows: Vec<_> = provider
            .models
            .iter()
            .zip(classify_provider_models(provider))
            .map(|(model, modalities)| {
                let modalities = modalities.as_ref().unwrap_or(&model["modalities"]);
                let id = model["id"].as_str().unwrap_or_default();
                let name = model["name"].as_str().unwrap_or(id);
                let unverified = modalities["unverified"] == true;
                let manual = model["manual"] == true;
                let opt_in = unverified && !manual;
                let speech = modalities["speechSynthesis"] == true;
                let lifecycle = modalities["lifecycle"].as_str();
                let known_chat = !modalities["source"].is_null() && modalities["textChat"] == true;
                let usable =
                    lifecycle != Some("retired") && (known_chat || unverified || manual || speech);
                ModelRow {
                    id: id.to_owned().into(),
                    name: name.to_owned().into(),
                    element_id: format!("provider-model-{id}").into(),
                    enable_label: ui_fmt!(
                        "settings.providers.provider_editor_subpage.accessible_name",
                        name,
                    )
                    .into(),
                    search_id: id.to_lowercase(),
                    search_name: name.to_lowercase(),
                    usable,
                    opt_in,
                    manual,
                }
            })
            .collect();
        let preserve_server_order =
            parse_auth_mode(provider.extra.get("authMode")) == AuthMode::OAuth;
        let rank = |row: &ModelRow| {
            if !row.usable {
                2
            } else {
                u8::from(
                    !initial_enabled
                        .get(row.id.as_ref())
                        .copied()
                        .unwrap_or_else(|| flags.enabled(row)),
                )
            }
        };
        if preserve_server_order {
            // Preserve the official server model display order for ChatGPT OAuth connections.
            rows.sort_by_key(rank);
        } else {
            rows.sort_by(|a, b| {
                rank(a)
                    .cmp(&rank(b))
                    .then_with(|| a.search_name.cmp(&b.search_name))
                    .then_with(|| a.search_id.cmp(&b.search_id))
            });
        }
        let matches = (0..rows.len()).collect();
        Self {
            rows: rows.into(),
            query: String::new(),
            matches,
            flags: Rc::new(flags),
        }
    }

    pub(super) fn initial_enabled(&self) -> HashMap<String, bool> {
        self.rows
            .iter()
            .map(|row| (row.id.to_string(), self.flags.enabled(row)))
            .collect()
    }

    fn matching(&mut self, query: String) -> Rc<[usize]> {
        if self.query != query {
            self.matches = self
                .rows
                .iter()
                .enumerate()
                .filter(|(_, row)| {
                    row.search_id.contains(&query) || row.search_name.contains(&query)
                })
                .map(|(index, _)| index)
                .collect();
            self.query = query;
        }
        self.matches.clone()
    }
}

fn visible_model_rows(view_top: Pixels, view_bottom: Pixels, count: usize) -> Range<usize> {
    let first = (f32::from(view_top) / MODEL_ROW_HEIGHT).floor().max(0.0) as usize;
    let end = (f32::from(view_bottom) / MODEL_ROW_HEIGHT).ceil().max(0.0) as usize;
    first.saturating_sub(MODEL_OVERSCAN).min(count)..end.saturating_add(MODEL_OVERSCAN).min(count)
}

impl SettingsView {
    fn edit_provider_models(
        &mut self,
        id: &str,
        edit: impl FnOnce(&mut ProviderFile) -> Result<(), &'static str>,
        cx: &mut Context<Self>,
    ) -> Option<ProviderFile> {
        let store = ProviderStore::new(&self.paths);
        let mut file = match store.load(id) {
            Ok(file) => file,
            Err(err) => {
                self.error(
                    ui_fmt!(
                        "settings.providers.save_provider_editor.save_error",
                        err = err
                    ),
                    cx,
                );
                return None;
            }
        };
        let previous = file.clone();
        if let Err(message) = edit(&mut file) {
            self.error(message, cx);
            return None;
        }
        if let Err(err) = store.save_if_current(&file, &previous) {
            self.error(
                ui_fmt!(
                    "settings.providers.save_provider_editor.save_error",
                    err = err
                ),
                cx,
            );
            return None;
        }
        cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
        Some(file)
    }

    pub(in crate::settings) fn submit_manual_model(&mut self, cx: &mut Context<Self>) {
        let Some((id, model_id)) = self.providers.editor.as_ref().and_then(|ed| {
            let pid = ed.editing_id.clone()?;
            let mid = ed.manual_model_input.read(cx).value().trim().to_owned();
            (!mid.is_empty()).then_some((pid, mid))
        }) else {
            return;
        };
        let Some(file) = self.edit_provider_models(
            &id,
            |file| {
                if file.models.iter().any(|model| model["id"] == model_id) {
                    return Err(ui_text!("settings.providers.manual_model.duplicate"));
                }
                file.models
                    .push(json!({"id": model_id, "name": model_id, "manual": true}));
                Ok(())
            },
            cx,
        ) else {
            return;
        };
        self.sync_provider_editor(file);
        if let Some(ed) = &mut self.providers.editor {
            ed.adding_model = false;
            ed.initial_enabled.insert(model_id, true);
        }
        cx.notify();
    }

    pub(super) fn remove_manual_model(
        &mut self,
        provider_id: &str,
        model_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.edit_provider_models(
            provider_id,
            |file| {
                file.models
                    .retain(|m| m["id"] != model_id || m["manual"] != true);
                for field in [
                    "disabledModelIds",
                    "enabledModelIds",
                    "translationOnlyModelIds",
                ] {
                    if let Some(ids) = file.extra.get_mut(field).and_then(Value::as_array_mut) {
                        ids.retain(|id| id != model_id);
                    }
                }
                Ok(())
            },
            cx,
        ) else {
            if let Some(ed) = &mut self.providers.editor {
                ed.deleting_model = None;
            }
            return;
        };
        self.sync_provider_editor(file);
        if let Some(ed) = &mut self.providers.editor {
            ed.deleting_model = None;
        }
        self.status(
            ui_fmt!(
                "settings.providers.remove_manual_model.delete_done",
                model_id = model_id
            ),
            cx,
        );
        cx.notify();
    }

    fn toggle_model_enabled(
        &mut self,
        provider_id: &str,
        model_id: &str,
        unverified_opt_in: bool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let field = if unverified_opt_in {
            "enabledModelIds"
        } else {
            "disabledModelIds"
        };
        self.set_model_flag(
            provider_id,
            model_id,
            field,
            enabled == unverified_opt_in,
            cx,
        );
    }

    fn set_model_flag(
        &mut self,
        provider_id: &str,
        model_id: &str,
        field: &str,
        present: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.edit_provider_models(
            provider_id,
            |file| {
                let mut ids = str_array(file.extra.get(field));
                ids.retain(|id| id != model_id);
                if present {
                    ids.push(model_id.to_owned());
                }
                file.extra.insert(field.into(), json!(ids));
                Ok(())
            },
            cx,
        ) else {
            return;
        };
        if let Some(editor) = &mut self.providers.editor
            && editor.editing_id.as_deref() == Some(provider_id)
        {
            // Keep sort order and search indices while editing model flags. Rebuild if
            // a refresh or an external edit has changed the definitions on disk.
            let same_catalog = editor.saved_provider.as_ref().is_some_and(|previous| {
                previous.kind == file.kind
                    && previous.base_url == file.base_url
                    && previous.models == file.models
            });
            let catalog = editor.model_catalog.get_mut();
            if !same_catalog {
                *catalog = None;
            } else if let Some(catalog) = catalog {
                catalog.flags = Rc::new(ModelFlags::new(&file));
            }
            editor.saved_provider = Some(Arc::new(file));
        }
        cx.notify();
    }

    pub(super) fn provider_models_card(
        &self,
        provider: &ProviderFile,
        ed: &ProviderEditorState,
        busy: bool,
        p: &mumo_core::theme::ThemePalette,
        scheme: mumo_core::theme::ColorScheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = ed.model_search.read(cx).value().trim().to_lowercase();
        let (models, matching, flags) = {
            let mut catalog = ed.model_catalog.borrow_mut();
            let catalog =
                catalog.get_or_insert_with(|| ModelCatalog::new(provider, &ed.initial_enabled));
            (
                catalog.rows.clone(),
                catalog.matching(query),
                catalog.flags.clone(),
            )
        };

        let pid_refresh = provider.id.clone();
        let is_testing = self.providers.testing.contains(&provider.id);

        let heading = section_heading()
            .child(row_copy(
                ui_text!("settings.providers.provider_models_card.model"),
                Some(&ui_fmt!(
                    "settings.providers.model_count",
                    provider.models.len()
                )),
                p,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        mumo_button(
                            "models-refresh-btn",
                            ButtonVariant::Ghost,
                            ButtonSize::Default,
                            p,
                        )
                        .disabled(busy)
                        .child(if is_testing {
                            spinning_svg(
                                "arrows-clockwise",
                                14.0,
                                900,
                                rgb(p.foreground.rgb()).into(),
                            )
                            .into_any_element()
                        } else {
                            icon(I::ArrowsClockwise, 14.).into_any_element()
                        })
                        .child(ui_text!("settings.providers.provider_models_card.update"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.refresh_provider(&pid_refresh, cx);
                        })),
                    )
                    .child(
                        mumo_button(
                            "models-add-manual-btn",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            p,
                        )
                        .disabled(busy || ed.adding_model)
                        .child(icon(I::Plus, 14.))
                        .child(ui_text!("settings.providers.add_model"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(editor) = &mut this.providers.editor {
                                editor.adding_model = true;
                                editor.manual_model_input.focus_handle(cx).focus(window, cx);
                                cx.notify();
                            }
                        })),
                    ),
            );
        let mut card = group_surface(p);

        if ed.adding_model {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .p(px(12.))
                    .border_b_1()
                    .border_color(surface_border(p))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(input_shell(p, Input::new(&ed.manual_model_input))),
                    )
                    .child(
                        mumo_button(
                            "manual-model-cancel",
                            ButtonVariant::Ghost,
                            ButtonSize::Default,
                            p,
                        )
                        .child(ui_text!("common.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(editor) = &mut this.providers.editor {
                                editor.adding_model = false;
                                cx.notify();
                            }
                        })),
                    )
                    .child(
                        mumo_button(
                            "manual-model-ok",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            p,
                        )
                        .child(ui_text!("common.add"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.submit_manual_model(cx);
                        })),
                    ),
            );
        }

        if !provider.models.is_empty() {
            card = card.child(
                div()
                    .px(px(16.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(surface_border(p))
                    .child(input_shell(
                        p,
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child(icon(I::MagnifyingGlass, 14.)),
                            )
                            .child(div().flex_1().min_w_0().child(Input::new(&ed.model_search))),
                    )),
            );
        }

        if matching.is_empty() {
            card = card.child(empty_note(
                if provider.models.is_empty() {
                    ui_text!("settings.providers.provider_models_card.model_update_add_error")
                } else {
                    ui_text!("settings.providers.provider_models_card.model_2")
                },
                p,
            ));
        } else {
            let provider_id: SharedString = provider.id.clone().into();
            let view = cx.entity().downgrade();
            let p = *p;
            let header = settings_group(heading, card.rounded_b(px(0.)).border_b_0());
            let height = px(matching.len() as f32 * MODEL_ROW_HEIGHT);
            // Use the existing scroll area's clip to mount only the visible rows. The canvas
            // reserves the full height, so the form and model list share one scrollbar.
            let rows = group_surface(&p).rounded_t(px(0.)).border_t_0().child(
                canvas(
                    move |bounds, window, cx| {
                        let clip = window.content_mask().bounds;
                        if clip.bottom() <= bounds.top() || clip.top() >= bounds.bottom() {
                            return None;
                        }
                        let range = visible_model_rows(
                            clip.top() - bounds.top(),
                            clip.bottom() - bounds.top(),
                            matching.len(),
                        );
                        let y = bounds.top() + px(range.start as f32 * MODEL_ROW_HEIGHT);
                        // Lay out the visible block together so each row shares one Taffy pass.
                        let mut block = div()
                            .flex()
                            .flex_col()
                            .w_full()
                            .children(range.map(|index| {
                                let model = &models[matching[index]];
                                let enabled = flags.enabled(model);
                                model.row(
                                    &provider_id,
                                    &view,
                                    index > 0,
                                    (busy, &p, scheme),
                                    enabled,
                                )
                            }))
                            .into_any_element();
                        block.prepaint_as_root(
                            point(bounds.left(), y),
                            size(
                                AvailableSpace::Definite(bounds.size.width),
                                AvailableSpace::MinContent,
                            ),
                            window,
                            cx,
                        );
                        Some(block)
                    },
                    |_, block, window, cx| {
                        if let Some(mut block) = block {
                            block.paint(window, cx);
                        }
                    },
                )
                .w_full()
                .h(height)
                .flex_shrink_0(),
            );
            return ModelSection {
                header: header.into_any_element(),
                rows: rows.into_any_element(),
            }
            .into_any_element();
        }

        settings_group(heading, card).into_any_element()
    }
}

// Keep both parts in the page scroll layout so the scrollbar tracks the full list.
struct ModelSection {
    header: AnyElement,
    rows: AnyElement,
}

impl Element for ModelSection {
    type RequestLayoutState = LayoutId;
    type PrepaintState = Pixels;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, LayoutId) {
        let header = self.header.request_layout(window, cx);
        let rows = self.rows.request_layout(window, cx);
        (
            window.request_layout(
                Style {
                    flex_direction: gpui_kit::FlexDirection::Column,
                    ..Default::default()
                },
                [header, rows],
                cx,
            ),
            header,
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        header: &mut LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) -> Pixels {
        let viewport = window.content_mask().bounds;
        let height = window.layout_bounds(*header).size.height;
        // Leave room for a row even when the manual entry form is open.
        let top = bounds.top().max(
            viewport
                .top()
                .min(viewport.bottom() - height - px(MODEL_ROW_HEIGHT)),
        );
        window.with_element_offset(point(px(0.), top - bounds.top()), |window| {
            self.header.prepaint(window, cx);
        });
        let bottom = top + height;
        below_header(window, bottom, |window| {
            self.rows.prepaint(window, cx);
        });
        bottom
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut LayoutId,
        bottom: &mut Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.header.paint(window, cx);
        below_header(window, *bottom, |window| self.rows.paint(window, cx));
    }
}

// Clip hit testing and painting to the same viewport.
fn below_header(window: &mut Window, bottom: Pixels, draw: impl FnOnce(&mut Window)) {
    let mut mask = window.content_mask();
    let offset = (bottom - mask.bounds.top()).clamp(px(0.), mask.bounds.size.height);
    mask.bounds.origin.y += offset;
    mask.bounds.size.height -= offset;
    window.with_content_mask(Some(mask), draw);
}

impl ModelRow {
    fn row(
        &self,
        provider_id: &SharedString,
        view: &gpui_kit::WeakEntity<SettingsView>,
        divider: bool,
        (busy, p, scheme): (
            bool,
            &mumo_core::theme::ThemePalette,
            mumo_core::theme::ColorScheme,
        ),
        enabled: bool,
    ) -> impl IntoElement {
        let opt_in = self.opt_in;
        let label = self.name.clone();
        let subtitle = self.id.clone();
        let subtitle_color = rgb(p.muted_foreground.rgb());
        group_row(p, divider)
            .id(self.element_id.clone())
            .w_full()
            .h(px(MODEL_ROW_HEIGHT))
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div().flex().items_center().gap(px(6.)).child(
                            div()
                                .min_w_0()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .text_color(if self.usable {
                                    rgb(p.foreground.rgb())
                                } else {
                                    subtitle_color
                                })
                                .child(label),
                        ),
                    )
                    .when(self.name != self.id, |copy| {
                        copy.child(
                            div()
                                .text_size(px(12.))
                                .text_color(subtitle_color)
                                .truncate()
                                .child(subtitle),
                        )
                    }),
            )
            .child({
                let view = view.clone();
                let pid = provider_id.clone();
                let mid = self.id.clone();
                mumo_switch("enabled", enabled, p, scheme)
                    .disabled(busy || !self.usable)
                    .accessibility_label(self.enable_label.clone())
                    .on_toggle(move |&next, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.toggle_model_enabled(&pid, &mid, opt_in, next, cx);
                        });
                    })
            })
            .when(self.manual, |row| {
                let view = view.clone();
                let mid = self.id.clone();
                row.child(with_tooltip(
                    mumo_button("remove", ButtonVariant::Destructive, ButtonSize::Icon, p)
                        .accessibility_label(ui_text!(
                            "settings.providers.provider_models_card.model_delete"
                        ))
                        .child(icon(I::Trash, 16.))
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                if let Some(editor) = &mut this.providers.editor {
                                    editor.deleting_model = Some(mid.to_string());
                                    cx.notify();
                                }
                            });
                        }),
                    "remove-model-tip",
                    ui_text!("common.delete"),
                    p,
                ))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_rows_cover_the_viewport_without_growing_with_the_catalog() {
        assert_eq!(visible_model_rows(px(-100.), px(420.), 3), 0..3);
        assert_eq!(visible_model_rows(px(700.), px(1120.), 1_000), 8..18);
        assert_eq!(
            visible_model_rows(px(69_650.), px(70_100.), 1_000),
            993..1_000
        );
    }

    #[test]
    fn oauth_provider_preserves_server_model_order() {
        let mut provider = ProviderFile::new(
            "chatgpt-oauth".into(),
            "ChatGPT".into(),
            "openai".into(),
            OPENAI_OFFICIAL_BASE_URL.into(),
        );
        provider.extra.insert("authMode".into(), json!("oauth"));
        provider.models = vec![
            json!({
                "id": "gpt-5.4",
                "name": "GPT-5.4",
                "modalities": { "textChat": true, "source": "siwc", "unverified": false }
            }),
            json!({
                "id": "gpt-5.4-mini",
                "name": "GPT-5.4 Mini",
                "modalities": { "textChat": true, "source": "siwc", "unverified": false }
            }),
            json!({
                "id": "gpt-4o",
                "name": "GPT-4o",
                "modalities": { "textChat": true, "source": "siwc", "unverified": false }
            }),
        ];
        let catalog = ModelCatalog::new(&provider, &HashMap::new());
        let ids: Vec<&str> = catalog.rows.iter().map(|r| r.id.as_ref()).collect();
        assert_eq!(ids, vec!["gpt-5.4", "gpt-5.4-mini", "gpt-4o"]);
    }
}
