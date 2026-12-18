use super::*;
use crate::assets::{PhosphorWeight, icon_weighted};
use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};

impl SettingsView {
    pub(in super::super) fn provider_models_card(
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
                ui_text!("settings.providers.models.title"),
                Some(&ui_fmt!("settings.providers.model_count", models.len())),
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
                        .text_label(ui_text!("settings.providers.models.update"))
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
                        .text_label(ui_text!("settings.providers.add_model"))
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
                    .child(div().flex_1().min_w_0().child(self.validation.decorate(
                        input_shell(p, Input::new(&ed.manual_model_input)),
                        &ed.manual_model_input,
                        p,
                    )))
                    .child(
                        mumo_button(
                            "manual-model-cancel",
                            ButtonVariant::Ghost,
                            ButtonSize::Default,
                            p,
                        )
                        .disabled(busy || is_testing)
                        .text_label(ui_text!("common.cancel"))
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
                        .disabled(busy || is_testing)
                        .text_label(ui_text!("common.add"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.submit_manual_model(window, cx);
                        })),
                    ),
            );
        }

        if !models.is_empty() {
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
                if models.is_empty() {
                    ui_text!("settings.providers.models.empty")
                } else {
                    ui_text!("settings.providers.models.no_matches")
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
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_role(TextRole::InteractiveItem)
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .text_color(if self.usable {
                                        rgb(p.foreground.rgb())
                                    } else {
                                        subtitle_color
                                    })
                                    .child(label),
                            )
                            .when_some(self.status, |row, status| row.child(status.badge(p))),
                    )
                    .when(self.name != self.id, |copy| {
                        copy.child(
                            div()
                                .text_role(TextRole::Helper)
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
                        .accessibility_label(ui_text!("settings.providers.models.model_delete"))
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

impl ModelStatus {
    fn badge(self, palette: &ThemePalette) -> impl IntoElement {
        let (label, symbol, weight, color, background) = match self {
            Self::Deprecated => {
                let warning = palette.status.warn;
                (
                    ui_text!("settings.providers.models.deprecated"),
                    I::Warning,
                    PhosphorWeight::Fill,
                    warning.color,
                    rgba_alpha(warning.color, warning.background_alpha),
                )
            }
            Self::Unavailable => (
                ui_text!("settings.providers.models.unavailable"),
                I::Minus,
                PhosphorWeight::Regular,
                palette.muted_foreground,
                rgb(palette.muted.rgb()).into(),
            ),
        };
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(px(4.))
            .px(px(6.))
            .rounded_full()
            .text_role(TextRole::CompactBadge)
            .text_color(rgb(color.rgb()))
            .bg(background)
            .child(icon_weighted(symbol, 12., weight))
            .child(label)
    }
}
