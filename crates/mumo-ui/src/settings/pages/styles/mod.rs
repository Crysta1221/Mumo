mod mark_picker;

use crate::components::button::ButtonLabelExt as _;
use crate::components::input::InputLabelExt as _;
use crate::components::{MumoPopover, with_tooltip_shortcut};
use crate::typography::{TextRole, TextRoleExt};

use gpui_kit::{
    Anchor,
    base::input::{Textarea, TextareaState},
};
use mumo_core::storage::Mode;
use mumo_core::style::{
    AUTO_STYLE, DEFAULT_MARK, PRESET_STYLES, StyleMark, WritingStyle, clean_mark, custom_styles,
};

use self::mark_picker::MarkPicker;
use crate::settings::*;

pub(in crate::settings) struct StyleEditor {
    original: Option<String>,
    name: Entity<InputState>,
    instruction: Entity<TextareaState>,
    picker: Entity<MarkPicker>,
    mark: String,
    scroll: ScrollHandle,
    return_focus: Option<FocusHandle>,
    _name_events: Subscription,
}

impl StyleEditor {
    pub(in crate::settings) fn is_composing(&self, window: &Window, cx: &App) -> bool {
        (self.name.read(cx).is_composing() && self.name.focus_handle(cx).is_focused(window))
            || (self.instruction.read(cx).is_composing()
                && self.instruction.focus_handle(cx).is_focused(window))
    }
}

impl SettingsView {
    pub(in crate::settings) fn styles_page(
        &self,
        settings: &SettingsFile,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let custom = custom_styles(settings);
        let custom_heading = parts::section_heading()
            .child(parts::row_copy(
                ui_text!("settings.styles.custom_styles"),
                None,
                &p,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .when(!custom.is_empty(), |row| {
                        row.child(
                            action("styles-clear", ui_text!("settings.styles.delete_all"), p)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.confirm(
                                        ui_text!(
                                            "settings.styles.customization.custom_style_delete"
                                        ),
                                        |this, cx| {
                                            this.change(
                                                SettingsChange::Styles,
                                                |settings| {
                                                    let names = raw_custom_names(settings);
                                                    settings
                                                        .extra
                                                        .insert("customStyles".into(), json!([]));
                                                    settings.extra.remove("styles");
                                                    rebind_styles(settings, &|style| {
                                                        names
                                                            .iter()
                                                            .any(|name| name == style)
                                                            .then(|| AUTO_STYLE.to_owned())
                                                    });
                                                },
                                                cx,
                                            );
                                        },
                                        cx,
                                    );
                                })),
                        )
                    })
                    .child(
                        mumo_button("styles-add", ButtonVariant::Default, ButtonSize::Sm, &p)
                            .child(icon(I::Plus, 14.))
                            .text_label(ui_text!("settings.styles.customization.style_add"))
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.edit_style(None, window, cx)
                                }),
                            ),
                    ),
            );
        let custom_card = parts::group_surface(&p)
            .when(custom.is_empty(), |group| {
                group.child(parts::empty_note(
                    ui_text!("settings.styles.customization.custom_style_add"),
                    &p,
                ))
            })
            .children(custom.iter().enumerate().map(|(index, style)| {
                self.style_row(
                    Some(index),
                    &style.mark,
                    &style.name,
                    &style.instruction,
                    index > 0,
                    cx,
                )
            }));
        let preset_group = parts::settings_group(
            parts::section_heading().child(parts::row_copy(
                ui_text!("settings.styles.customization.section_title"),
                None,
                &p,
            )),
            parts::group_surface(&p).children(PRESET_STYLES.iter().enumerate().map(
                |(index, preset)| {
                    let (name, description) = crate::preferences::style_presentation(preset.name)
                        .unwrap_or((preset.name, preset.instruction));
                    self.style_row(None, preset.mark, name, description, index > 0, cx)
                },
            )),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(parts::settings_group(custom_heading, custom_card))
            .child(preset_group)
            .into_any_element()
    }

    /// Presets use the same layout as custom styles, with actions reserved for custom entries.
    fn style_row(
        &self,
        editable_index: Option<usize>,
        mark: &str,
        name: &str,
        instruction: &str,
        divider: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        parts::group_row(&p, divider)
            .min_h(px(0.))
            .child(mark_view(mark))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(name.to_owned()),
                    )
                    .when(!instruction.is_empty(), |labels| {
                        let instruction_id: SharedString = match editable_index {
                            Some(index) => format!("style-instruction-custom-{index}").into(),
                            None => format!("style-instruction-preset-{name}").into(),
                        };
                        labels.child(with_tooltip(
                            div()
                                .id(instruction_id)
                                .text_role(TextRole::Helper)
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .line_clamp(2)
                                .child(instruction.to_owned()),
                            SharedString::from(format!("style-instruction-{name}")),
                            instruction.to_owned(),
                            &p,
                        ))
                    }),
            )
            .when_some(editable_index, |row, index| {
                let edit = WritingStyle {
                    mark: mark.to_owned(),
                    name: name.to_owned(),
                    instruction: instruction.to_owned(),
                    extra: Default::default(),
                };
                let name = name.to_owned();
                let group = SharedString::from(format!("style-actions-{index}"));
                row.group(group.clone())
                    .child(with_tooltip(
                        mumo_icon_button(
                            ("style-edit", index),
                            I::PencilSimple,
                            ui_text!("common.edit"),
                            ButtonSize::IconSm,
                            &p,
                        )
                        .text_color(rgb(p.muted_foreground.rgb()))
                        .opacity(0.)
                        .group_hover(group.clone(), |style| style.opacity(1.))
                        .focus_visible(|style| style.opacity(1.))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.edit_style(Some(&edit), window, cx);
                            },
                        )),
                        ("style-edit-tip", index),
                        ui_text!("common.edit"),
                        &p,
                    ))
                    .child(with_tooltip(
                        mumo_button(
                            ("style-delete", index),
                            ButtonVariant::Destructive,
                            ButtonSize::IconSm,
                            &p,
                        )
                        .opacity(0.)
                        .group_hover(group, |style| style.opacity(1.))
                        .focus_visible(|style| style.opacity(1.))
                        .accessibility_label(ui_text!("common.delete"))
                        .child(icon(I::Trash, 16.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let name = name.clone();
                            this.confirm(
                                ui_text!("settings.styles.delete_confirmation"),
                                move |this, cx| {
                                    this.change(
                                        SettingsChange::Styles,
                                        move |settings| {
                                            let mut styles = raw_styles(settings);
                                            styles.retain(|style| {
                                                style["name"].as_str().map(str::trim)
                                                    != Some(name.as_str())
                                            });
                                            settings
                                                .extra
                                                .insert("customStyles".into(), json!(styles));
                                            settings.extra.remove("styles");
                                            // A mode that used the removed style goes back to お任せ.
                                            rebind_styles(settings, &|style| {
                                                (style == name.as_str())
                                                    .then(|| AUTO_STYLE.to_owned())
                                            });
                                        },
                                        cx,
                                    );
                                },
                                cx,
                            );
                        })),
                        ("style-delete-tip", index),
                        ui_text!("common.delete"),
                        &p,
                    ))
            })
    }

    /// The custom style editor: the mark picker beside the name, then the instruction.
    pub(in crate::settings) fn style_editor_subpage(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let Some(editor) = &self.style_editor else {
            return div().into_any_element();
        };
        let picker = editor.picker.clone();
        let mark = editor.mark.clone();
        let mark_child = match StyleMark::parse(&mark) {
            StyleMark::Emoji(emoji) => div()
                .text_size(px(20.))
                .line_height(px(20.))
                .child(emoji.to_owned())
                .into_any_element(),
            StyleMark::Icon(name) => I::from_pascal_name(name).map_or_else(
                || div().child(DEFAULT_MARK.to_owned()).into_any_element(),
                |symbol| icon(symbol, 20.).into_any_element(),
            ),
        };
        let trigger = mumo_button(
            "style-mark-trigger",
            ButtonVariant::Outline,
            ButtonSize::Icon,
            &p,
        )
        .w(px(36.))
        .h(px(36.))
        .flex_shrink_0()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .accessibility_label(ui_text!("settings.styles.editor.choose_icon"))
        .child(mark_child);
        let settings = cx.entity().downgrade();
        let popover = MumoPopover::new("style-mark-picker")
            .anchor(Anchor::BottomLeft)
            .track_focus(&picker.read(cx).search_focus(cx))
            .trigger(trigger)
            .on_open_change({
                let picker = picker.clone();
                move |open, window, cx| {
                    if *open {
                        let value = settings
                            .upgrade()
                            .and_then(|settings| {
                                settings
                                    .read(cx)
                                    .style_editor
                                    .as_ref()
                                    .map(|editor| editor.mark.clone())
                            })
                            .unwrap_or_else(|| DEFAULT_MARK.to_owned());
                        picker.update(cx, |picker, cx| picker.reset(value, window, cx));
                    }
                }
            })
            .content({
                let picker = picker.clone();
                move |_, _, cx| {
                    let popover = cx.weak_entity();
                    picker.update(cx, |picker, cx| {
                        picker.attach(p, popover);
                        cx.notify();
                    });
                    picker
                }
            });
        let title = editor.original.as_ref().map_or_else(
            || ui_text!("settings.styles.customization.style_add").to_owned(),
            |name| ui_fmt!("settings.styles.editor.edit_title", name),
        );
        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(parts::back_button(
                "style-editor-back",
                false,
                &p,
                cx.listener(|this, _, window, cx| this.back(window, cx)),
            ))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(title),
            );
        let border = if self.validation.matches(&editor.name) {
            p.destructive
        } else if editor.name.focus_handle(cx).is_focused(window) {
            p.ring
        } else {
            p.input
        };
        let instruction_border = if editor.instruction.focus_handle(cx).is_focused(window) {
            p.ring
        } else {
            p.input
        };
        let name = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(parts::field_label(
                ui_text!("settings.styles.editor.name"),
                &p,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(popover)
                    .child(
                        div()
                            .id("style-name-shell")
                            .flex_1()
                            .min_w_0()
                            .h(px(36.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(border.rgb()))
                            .bg(rgba_alpha(p.input, 0.30))
                            .child(div().min_w_0().flex_1().child(Input::new(&editor.name))),
                    ),
            );
        let instructions = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(parts::field_label(
                ui_text!("settings.styles.editor.instructions_label"),
                &p,
            ))
            .child(
                div()
                    .id("style-instruction-shell")
                    .min_h(px(96.))
                    .p(px(12.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(rgb(instruction_border.rgb()))
                    .bg(rgba_alpha(p.input, 0.30))
                    .child(Textarea::new(&editor.instruction)),
            );
        let save = if editor.original.is_some() {
            ui_text!("common.save")
        } else {
            ui_text!("common.add")
        };
        let footer = div().flex().justify_end().child(with_tooltip_shortcut(
            mumo_button(
                "styles-save",
                ButtonVariant::Default,
                ButtonSize::Default,
                &p,
            )
            .text_label(save)
            .on_click(cx.listener(|this, _, window, cx| this.save_style(window, cx))),
            "styles-save-tip",
            save,
            &["Ctrl", "Enter"],
            &p,
        ));
        let mut sections = vec![name.into_any_element(), instructions.into_any_element()];
        sections.push(footer.into_any_element());
        div()
            .id("style-editor")
            .min_h_0()
            .flex()
            .flex_1()
            .capture_key_down(
                cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "enter"
                        && (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
                        && this
                            .style_editor
                            .as_ref()
                            .is_some_and(|editor| !editor.is_composing(window, cx))
                    {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.save_style(window, cx);
                    }
                }),
            )
            .child(parts::settings_subpage(
                "style-editor-subpage",
                header.into_any_element(),
                &editor.scroll,
                sections,
                None,
                Some(self.field_toast(cx)),
            ))
            .into_any_element()
    }

    /// Opens the editor for a new style or the given custom one, with the mark picker ready.
    fn edit_style(
        &mut self,
        existing: Option<&WritingStyle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .input_label(ui_text!("settings.styles.editor.name"))
                .placeholder(ui_text!("settings.styles.editor.name_placeholder"))
                .default_value(existing.map_or("", |style| style.name.as_str()))
        });
        let instruction = cx.new(|cx| {
            TextareaState::new(window, cx)
                .input_label(ui_text!("settings.styles.editor.instructions_label"))
                .placeholder(ui_text!("settings.styles.editor.instruction_placeholder"))
                .default_value(existing.map_or("", |style| style.instruction.as_str()))
                .auto_grow(3, 10)
        });
        let name_events = cx.subscribe_in(
            &name,
            window,
            |this, field, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } if !field.read(cx).is_composing() => {
                    this.save_style(window, cx);
                }
                _ => {}
            },
        );
        let settings = cx.weak_entity();
        let picker = cx.new(|cx| MarkPicker::new(settings, window, cx));
        let return_focus = window.focused(cx);
        self.style_editor = Some(StyleEditor {
            original: existing.map(|style| style.name.clone()),
            name: name.clone(),
            instruction,
            picker,
            mark: existing.map_or_else(|| DEFAULT_MARK.to_owned(), |style| style.mark.clone()),
            scroll: ScrollHandle::new(),
            return_focus,
            _name_events: name_events,
        });
        name.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    pub(in crate::settings) fn close_style_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.style_editor.take() {
            editor
                .return_focus
                .unwrap_or_else(|| self.focus.clone())
                .focus(window, cx);
            cx.notify();
        }
    }

    pub(in crate::settings) fn set_style_mark(&mut self, mark: String, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.style_editor
            && editor.mark != mark
        {
            editor.mark = mark;
            cx.notify();
        }
    }

    fn save_style(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.style_editor else {
            return;
        };
        let existing = editor.original.clone();
        let name = editor.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            self.show_style_error(
                ui_text!("settings.styles.validation.name_required").into(),
                window,
                cx,
            );
            return;
        }
        let instruction = editor.instruction.read(cx).value().trim().to_owned();
        let mark = clean_mark(&editor.mark);
        let settings = self.store.snapshot();
        let mut styles = raw_styles(&settings);
        let taken = PRESET_STYLES.iter().any(|preset| preset.name == name)
            || styles.iter().any(|style| {
                style["name"].as_str().map(str::trim) == Some(name.as_str())
                    && existing.as_deref() != Some(name.as_str())
            });
        if taken {
            self.show_style_error(
                ui_fmt!("settings.styles.validation.duplicate_name", name = name),
                window,
                cx,
            );
            return;
        }
        let lookup = existing.clone().unwrap_or_else(|| name.to_owned());
        let mut record = styles
            .iter()
            .find(|style| style["name"].as_str().map(str::trim) == Some(lookup.as_str()))
            .cloned()
            .unwrap_or_else(|| json!({}));
        // Fields are written whole; unknown keys of an existing record are kept as they are.
        record["emoji"] = json!(mark);
        record["name"] = json!(name);
        record["instruction"] = json!(instruction);
        put_record(&mut styles, "name", &lookup, record);
        let saved = self.change(
            SettingsChange::Styles,
            |settings| {
                settings.extra.insert("customStyles".into(), json!(styles));
                // The previous writer dropped the legacy `styles` key once `customStyles` existed.
                settings.extra.remove("styles");
                if let Some(original) = existing {
                    rebind_styles(settings, &|style| {
                        (style == original.as_str()).then(|| name.to_owned())
                    });
                }
            },
            cx,
        );
        if saved {
            self.close_style_editor(window, cx);
        }
    }
    fn show_style_error(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &self.style_editor {
            self.field_error(
                editor.name.clone(),
                editor.scroll.clone(),
                message,
                window,
                cx,
            );
        }
    }
}

/// The mark uses the same 20 px slot for an emoji or a Phosphor icon.
fn mark_view(mark: &str) -> Div {
    let mark = match StyleMark::parse(mark) {
        StyleMark::Emoji(emoji) => div()
            .text_size(px(17.))
            .line_height(px(20.))
            .child(emoji.to_owned()),
        StyleMark::Icon(name) => I::from_pascal_name(name).map_or_else(
            || div().text_size(px(17.)).child(DEFAULT_MARK.to_owned()),
            |symbol| icon(symbol, 17.),
        ),
    };
    div()
        .size(px(20.))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(mark)
}

/// The stored list as written, falling back to the legacy `styles` key for old files.
fn raw_styles(settings: &SettingsFile) -> Vec<Value> {
    if settings.extra.contains_key("customStyles") {
        records(settings, "customStyles")
    } else {
        records(settings, "styles")
    }
}

fn raw_custom_names(settings: &SettingsFile) -> Vec<String> {
    raw_styles(settings)
        .iter()
        .filter_map(|style| style["name"].as_str().map(|name| name.trim().to_owned()))
        .collect()
}

/// Replaces a matching record or appends the new one, so edits keep their place in the list.
fn put_record(list: &mut Vec<Value>, key: &str, lookup: &str, value: Value) {
    match list
        .iter_mut()
        .find(|item| item[key].as_str().map(str::trim) == Some(lookup))
    {
        Some(existing) => *existing = value,
        None => list.push(value),
    }
}

/// Moves every mode off a renamed or removed style; `map` returns the replacement, if any.
fn rebind_styles(settings: &mut SettingsFile, map: &dyn Fn(&str) -> Option<String>) {
    for mode in Mode::ALL {
        if let Some(setting) = settings.extra.get_mut(mode.id())
            && let Some(style) = setting["style"].as_str().map(str::to_owned)
            && let Some(next) = map(&style)
        {
            setting["style"] = json!(next);
        }
    }
}
