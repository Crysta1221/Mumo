mod view;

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
    status: Option<ModelStatus>,
    usable: bool,
    opt_in: bool,
    manual: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModelStatus {
    Deprecated,
    Unavailable,
}

struct ModelFlags {
    enabled: HashSet<String>,
    disabled: HashSet<String>,
}

impl ModelFlags {
    fn new(provider: &ProviderFile) -> Self {
        Self {
            enabled: provider.enabled_model_ids().map(str::to_owned).collect(),
            disabled: provider.disabled_model_ids().map(str::to_owned).collect(),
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
            .filter_map(|(model, modalities)| {
                let id = model.id()?;
                let modalities = modalities.as_deref().or_else(|| model.modalities());
                let name = model.name().unwrap_or(id);
                let unverified = modalities.is_some_and(|m| m.unverified());
                let manual = model.manual();
                let opt_in = unverified && !manual;
                let speech = modalities.is_some_and(|m| m.speech_synthesis());
                let lifecycle = modalities.and_then(|m| m.lifecycle());
                let known_chat = modalities.is_some_and(|m| m.known_chat());
                let can_generate = modalities.is_none_or(|m| m.generation_supported());
                let usable = lifecycle != Some("retired")
                    && (speech || can_generate && (known_chat || unverified || manual));
                let status = match lifecycle {
                    Some("deprecated") => Some(ModelStatus::Deprecated),
                    _ if !usable => Some(ModelStatus::Unavailable),
                    _ => None,
                };
                Some(ModelRow {
                    id: id.to_owned().into(),
                    name: name.to_owned().into(),
                    element_id: format!("provider-model-{id}").into(),
                    enable_label: ui_fmt!("settings.providers.form.toggle_accessible_name", name,)
                        .into(),
                    search_id: id.to_lowercase(),
                    search_name: name.to_lowercase(),
                    status,
                    usable,
                    opt_in,
                    manual,
                })
            })
            .collect();
        let preserve_server_order = provider.auth_mode() == Some(AuthMode::OAuth);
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
                    ui_fmt!("settings.providers.validation.save_error", err = err),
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
                ui_fmt!("settings.providers.validation.save_error", err = err),
                cx,
            );
            return None;
        }
        self.providers.invalidate_catalog();
        cx.emit(SettingsEvent::Changed(SettingsChange::Providers));
        Some(file)
    }

    pub(in crate::settings) fn submit_manual_model(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ed) = self
            .providers
            .editor
            .as_ref()
            .filter(|ed| ed.adding_model && !ed.busy)
        else {
            return;
        };
        let Some(id) = ed.editing_id.clone() else {
            return;
        };
        if self.providers.testing.contains(&id) {
            return;
        }
        let model_id = ed.manual_model_input.read(cx).value().trim().to_owned();
        let duplicate = ed.saved_provider.as_ref().is_some_and(|file| {
            file.models
                .iter()
                .any(|model| model.id() == Some(model_id.as_str()))
        });
        if model_id.is_empty() || duplicate {
            let message = if duplicate {
                ui_text!("settings.providers.manual_model.duplicate")
            } else {
                ui_text!("settings.providers.manual_model.required")
            };
            self.field_error(
                ed.manual_model_input.clone(),
                ed.scroll.clone(),
                message,
                window,
                cx,
            );
            return;
        }
        let Some(file) = self.edit_provider_models(
            &id,
            |file| {
                if file
                    .models
                    .iter()
                    .any(|model| model.id() == Some(model_id.as_str()))
                {
                    return Err(ui_text!("settings.providers.manual_model.duplicate"));
                }
                file.models
                    .push(ProviderModel::manual_model(model_id.clone()));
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
                    .retain(|m| m.id() != Some(model_id) || !m.manual());
                file.clear_model_flags(model_id);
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
                "settings.providers.models.manual_deleted",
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
            ModelFlag::Enabled
        } else {
            ModelFlag::Disabled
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
        field: ModelFlag,
        present: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.edit_provider_models(
            provider_id,
            |file| {
                file.set_model_flag(field, model_id, present);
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
}

#[cfg(test)]
mod tests;
