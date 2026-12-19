use crate::components::button::ButtonLabelExt as _;
use crate::components::input::InputLabelExt as _;
use crate::settings::*;

/// Past this many terms the list gets a filter field, like the previous implementation.
const FILTER_AFTER: usize = 10;

impl SettingsView {
    pub(in crate::settings) fn begin_glossary(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .input_label(ui_text!("settings.glossary.filter_placeholder"))
                .placeholder(ui_text!("settings.glossary.filter_placeholder"))
        });
        let events = cx.subscribe_in(&search, window, |_, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.glossary_search = Some(search);
        self.glossary_events = Some(events);
    }

    pub(in crate::settings) fn glossary_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let settings = self.store.snapshot();
        let terms = records(&settings, "glossary");
        let query = self
            .glossary_search
            .as_ref()
            .map(|field| field.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        let filtering = terms.len() > FILTER_AFTER && !query.is_empty();
        let shown: Vec<(usize, &Value)> = terms
            .iter()
            .enumerate()
            .filter(|(_, term)| {
                !filtering
                    || format!(
                        "{}\n{}",
                        term["source"].as_str().unwrap_or_default(),
                        term["target"].as_str().unwrap_or_default()
                    )
                    .to_lowercase()
                    .contains(&query)
            })
            .collect();
        let heading = parts::section_heading()
            .child(parts::row_copy(
                ui_fmt!("settings.glossary.saved_term_count", terms.len()),
                Some(ui_text!("settings.glossary.use_glossary_hint")),
                &p,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .when(!terms.is_empty(), |row| {
                        row.child(
                            action(
                                "glossary-clear",
                                ui_text!("settings.glossary.delete_all"),
                                p,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm(
                                    ui_text!("settings.glossary.delete_all_confirmation"),
                                    |this, cx| {
                                        this.set_extra(
                                            SettingsChange::Glossary,
                                            "glossary",
                                            json!([]),
                                            cx,
                                        );
                                    },
                                    cx,
                                );
                            })),
                        )
                    })
                    .child(
                        mumo_button("glossary-add", ButtonVariant::Default, ButtonSize::Sm, &p)
                            .child(icon(I::Plus, 14.))
                            .text_label(ui_text!("settings.glossary.add_term"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.edit_glossary(None, window, cx)
                            })),
                    ),
            );
        let has_filter = terms.len() > FILTER_AFTER;
        let card = parts::group_surface(&p)
            .when(has_filter, |body| body.child(self.glossary_filter()))
            .when(terms.is_empty(), |body| {
                body.child(parts::empty_note(ui_text!("settings.glossary.empty"), &p))
            })
            .when(!terms.is_empty() && shown.is_empty(), |body| {
                body.child(setting_row(
                    ui_text!("settings.glossary.no_matching_terms"),
                    ui_text!("settings.glossary.try_different_filter"),
                    p,
                ))
            })
            .children(
                shown
                    .into_iter()
                    .enumerate()
                    .map(|(position, (index, term))| {
                        self.glossary_row(index, term, has_filter || position > 0, cx)
                    }),
            );
        parts::settings_group(heading, card).into_any_element()
    }

    fn glossary_filter(&self) -> Div {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(6.))
            .rounded_full()
            .bg(rgb(p.content.rgb()))
            .child(icon(I::MagnifyingGlass, 14.))
            .when_some(self.glossary_search.clone(), |row, field| {
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .py(px(3.))
                        .child(Input::new(&field)),
                )
            })
    }

    fn glossary_row(
        &self,
        index: usize,
        term: &Value,
        divider: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let id = term["id"].as_str().unwrap_or_default().to_owned();
        let source = term["source"].as_str().unwrap_or_default();
        let target = term["target"].as_str().unwrap_or_default();
        let note = term["note"].as_str().unwrap_or_default().to_owned();
        let edit = term.clone();
        let terms = div()
            .text_role(TextRole::InteractiveItem)
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(p.foreground.rgb()))
            .line_clamp(2)
            .text_ellipsis()
            .child(format!("{source} → {target}"));
        parts::group_row(&p, divider)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .gap(px(2.))
                    .child(terms)
                    .when(!note.is_empty(), |labels| {
                        labels.child(
                            div()
                                .text_role(TextRole::Helper)
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .line_clamp(2)
                                .text_ellipsis()
                                .child(note),
                        )
                    }),
            )
            .child(with_tooltip(
                mumo_icon_button(
                    ("glossary-edit", index),
                    I::PencilSimple,
                    ui_text!("common.edit"),
                    ButtonSize::IconSm,
                    &p,
                )
                .text_color(rgb(p.muted_foreground.rgb()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.edit_glossary(Some(&edit), window, cx)
                })),
                ("glossary-edit-tip", index),
                ui_text!("common.edit"),
                &p,
            ))
            .child(with_tooltip(
                mumo_button(
                    ("glossary-delete", index),
                    ButtonVariant::Destructive,
                    ButtonSize::IconSm,
                    &p,
                )
                .accessibility_label(ui_text!("common.delete"))
                .child(icon(I::Trash, 16.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let id = id.clone();
                    this.confirm(
                        ui_text!("settings.glossary.delete_term_confirmation"),
                        move |this, cx| {
                            this.change(
                                SettingsChange::Glossary,
                                |settings| {
                                    let mut terms = records(settings, "glossary");
                                    terms.retain(|term| term["id"] != id);
                                    settings.extra.insert("glossary".into(), json!(terms));
                                },
                                cx,
                            );
                        },
                        cx,
                    );
                })),
                ("glossary-delete-tip", index),
                ui_text!("common.delete"),
                &p,
            ))
    }

    fn edit_glossary(
        &mut self,
        existing: Option<&Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = |key: &str| {
            existing
                .and_then(|term| term[key].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let editing = existing
            .and_then(|term| term["id"].as_str())
            .map(str::to_owned);
        self.begin_form(
            editing,
            vec![
                (
                    ui_text!("settings.glossary.fields.source"),
                    saved("source"),
                    false,
                ),
                (
                    ui_text!("settings.glossary.fields.target"),
                    saved("target"),
                    false,
                ),
                (
                    ui_text!("settings.glossary.fields.note"),
                    saved("note"),
                    false,
                ),
            ],
            0,
            window,
            cx,
        );
    }

    pub(in crate::settings) fn glossary_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .flex_col()
            .gap(px(13.))
            .child(self.field(0, ui_text!("settings.glossary.fields.source")))
            .child(self.field(1, ui_text!("settings.glossary.fields.target")))
            .child(self.field(2, ui_text!("settings.glossary.fields.optional_note")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        mumo_button(
                            "glossary-cancel",
                            ButtonVariant::Ghost,
                            ButtonSize::Default,
                            &p,
                        )
                        .text_label(ui_text!("common.cancel"))
                        .on_click(cx.listener(|this, _, window, cx| this.back(window, cx))),
                    )
                    .child(
                        mumo_button(
                            "glossary-save",
                            ButtonVariant::Default,
                            ButtonSize::Default,
                            &p,
                        )
                        .text_label(ui_text!("common.save"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.save_glossary(window, cx)),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn save_glossary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.form.as_ref() else {
            return;
        };
        let existing = &form.glossary_id;
        let existing = existing.clone();
        let fields: Vec<String> = form
            .fields
            .iter()
            .map(|field| field.read(cx).value().trim().to_owned())
            .collect();
        if fields[0].is_empty() {
            return self.field_error(
                form.fields[0].clone(),
                self.scroll.clone(),
                ui_text!("settings.glossary.validation.source_required"),
                window,
                cx,
            );
        }
        if fields[1].is_empty() {
            return self.field_error(
                form.fields[1].clone(),
                self.scroll.clone(),
                ui_text!("settings.glossary.validation.target_required"),
                window,
                cx,
            );
        }
        let settings = self.store.snapshot();
        let mut terms = records(&settings, "glossary");
        let source = fields[0].to_lowercase();
        if terms.iter().any(|term| {
            term["id"].as_str() != existing.as_deref()
                && term["source"]
                    .as_str()
                    .is_some_and(|other| other.trim().to_lowercase() == source)
        }) {
            return self.field_error(
                form.fields[0].clone(),
                self.scroll.clone(),
                ui_text!("settings.glossary.validation.duplicate_source"),
                window,
                cx,
            );
        }
        let id = existing.unwrap_or_else(|| Uuid::new_v4().to_string());
        let mut term = terms
            .iter()
            .find(|term| term["id"] == id)
            .cloned()
            .unwrap_or_else(|| json!({}));
        term["id"] = json!(id);
        term["source"] = json!(fields[0]);
        term["target"] = json!(fields[1]);
        if fields[2].is_empty() {
            if let Some(record) = term.as_object_mut() {
                record.remove("note");
            }
        } else {
            term["note"] = json!(fields[2]);
        }
        if let Some(slot) = terms.iter_mut().find(|term| term["id"] == id) {
            *slot = term;
        } else {
            terms.push(term);
        }
        let saved = self.change(
            SettingsChange::Glossary,
            |settings| {
                settings.extra.insert("glossary".into(), json!(terms));
            },
            cx,
        );
        if saved {
            self.form = None;
            // Clear the filter so a just-edited term stays on screen.
            if let Some(field) = self.glossary_search.clone() {
                field.update(cx, |input, cx| input.set_value("", window, cx));
            }
            self.focus.focus(window, cx);
            cx.notify();
        }
    }
}
