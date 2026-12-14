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
