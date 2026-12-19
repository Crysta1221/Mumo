use super::*;

impl Hud {
    fn picker_open(&self, command: Command, cx: &App) -> bool {
        self.panel
            .as_ref()
            .is_some_and(|panel| panel.view.read(cx).mode.picker() == Some(command))
    }

    fn model_button(&self, p: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let command = Command::Model;
        self.trigger(
            command,
            mumo_button("capture-model", ButtonVariant::Ghost, ButtonSize::IconSm, p)
                .bg(rgba_alpha(p.muted, 0.7))
                .text_color(rgb(p.muted_foreground.rgb()))
                .when(self.picker_open(command, cx), |btn| {
                    btn.bg(hover_strong_bg(p))
                })
                .accessibility_label(command.label())
                .child(model_icon(self.active_model(), p))
                .on_click(cx.listener(move |this, _, _, cx| this.invoke(command, cx))),
        )
    }

    fn language_button(&self, p: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let command = Command::Languages;
        self.trigger(
            command,
            mumo_button(
                "capture-languages",
                ButtonVariant::Ghost,
                ButtonSize::IconSm,
                p,
            )
            .text_color(rgb(p.foreground.rgb()))
            .when(self.picker_open(command, cx), |btn| {
                btn.bg(hover_strong_bg(p))
            })
            .accessibility_label(command.label())
            .child(icon(I::Globe, 16.))
            .on_click(cx.listener(move |this, _, _, cx| this.invoke(command, cx))),
        )
    }

    fn action(
        &self,
        command: Command,
        glyph: I,
        p: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let disabled = match command {
            Command::Reselect => self.state.selecting,
            Command::Peek | Command::Translation | Command::Copy => {
                self.state.selecting || !self.state.has_translation
            }
            _ => false,
        };
        let active = (command == Command::Reselect && self.state.selecting)
            || (command == Command::Peek && self.state.peeking)
            || (command == Command::Translation
                && (self.picker_open(command, cx)
                    || (!disabled && snapshot::snapshot_translation_needs_reader())));
        let button = mumo_button(
            ("capture-action", command as usize),
            if command == Command::Close {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Ghost
            },
            ButtonSize::IconSm,
            p,
        )
        .accessibility_label(command.label())
        .text_color(rgb(p.foreground.rgb()))
        .disabled(disabled)
        .opacity(if disabled { 0.5 } else { 1. })
        .when(active, |btn| {
            btn.bg(rgb(p.accent.rgb()))
                .text_color(rgb(p.accent_foreground.rgb()))
        })
        .child(icon(glyph, 16.))
        .on_click(cx.listener(move |this, _, _, cx| this.invoke(command, cx)));
        self.trigger(command, button)
    }
}

impl Command {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Model => mumo_ui::ui_text!("shell.hud.model_accessible"),
            Self::Languages => mumo_ui::ui_text!("shell.hud.language_accessible"),
            Self::Translate => mumo_ui::ui_text!("common.translate"),
            Self::Reselect => mumo_ui::ui_text!("shell.hud.region"),
            Self::Peek => mumo_ui::ui_text!("shell.hud.toggle_peek"),
            Self::Translation => mumo_ui::ui_text!("shell.hud.show_translation"),
            Self::Copy => mumo_ui::ui_text!("shell.hud.translation_copy"),
            Self::Close => mumo_ui::ui_text!("common.close"),
        }
    }
}

impl Render for Hud {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = (self.colors)(cx);
        let surface = native::client_size(self.native).unwrap_or(window.viewport_size());
        let compact = surface.width < native::COMPACT_WIDTH;
        let can_translate =
            self.state.has_region && !self.state.selecting && !self.state.translating;
        let translate_label = if self.state.translating {
            mumo_ui::ui_text!("common.translating")
        } else {
            Command::Translate.label()
        };
        let translate = mumo_button(
            "capture-translate",
            ButtonVariant::Default,
            if compact {
                ButtonSize::Icon
            } else {
                ButtonSize::Default
            },
            &p,
        )
        .when(!compact, |btn| btn.min_w(px(96.)))
        .accessibility_label(translate_label)
        .disabled(!can_translate)
        .opacity(if can_translate { 1. } else { 0.5 })
        .child(if self.state.translating && !cx.reduce_motion() {
            spinning_svg(
                "circle-notch",
                16.,
                1000,
                rgb(p.primary_foreground.rgb()).into(),
            )
            .into_any_element()
        } else {
            icon(
                if self.state.translating {
                    I::CircleNotch
                } else {
                    I::Translate
                },
                16.,
            )
            .into_any_element()
        })
        .when(!compact, |btn| btn.child(translate_label))
        .on_click(cx.listener(|this, _, _, cx| this.invoke(Command::Translate, cx)));
        let translate = self.trigger(Command::Translate, translate);
        let left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(if compact { 2. } else { 4. }))
            .child(
                div()
                    .id("capture-drag")
                    .w(px(20.))
                    .h(px(32.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .window_control_area(WindowControlArea::Drag)
                    .text_color(rgb(p.muted_foreground.rgb()))
                    .child(icon(I::DotsSixVertical, 16.))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.dismiss(cx)),
                    ),
            )
            .child(self.model_button(&p, cx))
            .child(self.language_button(&p, cx))
            .when(compact, |group| {
                group.child(self.action(Command::Reselect, I::Crop, &p, cx))
            });
        let actions = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(2.))
            .when(!compact, |group| {
                group.child(self.action(Command::Reselect, I::Crop, &p, cx))
            })
            .child(self.action(
                Command::Peek,
                if self.state.peeking {
                    I::EyeSlash
                } else {
                    I::Eye
                },
                &p,
                cx,
            ))
            .child(self.action(Command::Translation, I::TextAa, &p, cx))
            .child(self.action(
                Command::Copy,
                if self.copied { I::Check } else { I::Copy },
                &p,
                cx,
            ));
        let toolbar = div()
            .w_full()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(if compact { 4. } else { 8. }))
            .px(px(if compact { 4. } else { 8. }))
            .py(px(6.))
            .rounded_full()
            .bg(rgba_alpha(p.card, 0.95))
            .border_1()
            .border_color(rgb(p.border.rgb()))
            .shadow_lg()
            .child(left)
            .child(translate)
            .child(
                actions.child(
                    div()
                        .flex_shrink_0()
                        .ml(px(if compact { 4. } else { 10. }))
                        .child(self.action(Command::Close, I::X, &p, cx)),
                ),
            );
        div()
            .text_role(TextRole::UiBody)
            .id("capture-hud")
            .w(surface.width)
            .h(surface.height)
            .on_mouse_move(
                cx.listener(|this, event: &gpui_kit::MouseMoveEvent, window, cx| {
                    let command = if event.pressed_button.is_none() {
                        [
                            Command::Model,
                            Command::Languages,
                            Command::Translate,
                            Command::Reselect,
                            Command::Peek,
                            Command::Translation,
                            Command::Copy,
                            Command::Close,
                        ]
                        .into_iter()
                        .find(|&command| {
                            this.anchors.borrow()[command as usize]
                                .is_some_and(|bounds| bounds.contains(&event.position))
                        })
                    } else {
                        None
                    };
                    if let Some(command) = command {
                        this.tooltip(command, window, cx);
                    } else if this.hovered.is_some() {
                        this.hide_tip(cx);
                    }
                }),
            )
            .on_mouse_exit(cx.listener(|this, _, _, cx| this.hide_tip(cx)))
            .capture_key_down(
                cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.invoke(Command::Close, cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }),
            )
            .flex()
            .flex_col()
            .items_center()
            .px(px(8.))
            .pt(px(4.))
            .gap(px(6.))
            .font(ui_font())
            .text_color(rgb(p.card_foreground.rgb()))
            .relative()
            .child(toolbar)
            .child(
                mumo_toast("capture-error-toast", self.toast.clone(), &p)
                    .bottom_offset(12.)
                    .on_dismiss(cx.listener(|this, _, _, cx| this.dismiss_toast(cx))),
            )
    }
}

fn model_icon(model: Option<&SnapshotModelOption>, p: &ThemePalette) -> AnyElement {
    let kind = model.map(|model| model.kind.as_str());
    let muted = rgb(p.muted_foreground.rgb());
    match kind {
        Some("gemini") => {
            if let Some(image) = color_logo_image("gemini-color", 32) {
                return img(image).size(px(16.)).flex_shrink_0().into_any_element();
            }
        }
        Some("anthropic") => {
            if let Some(image) = color_logo_image("claude-color", 32) {
                return img(image).size(px(16.)).flex_shrink_0().into_any_element();
            }
        }
        Some("openai") => {
            return mono_logo_svg("logos/openai.svg", 16., muted.into()).into_any_element();
        }
        Some("groq") => {
            return mono_logo_svg("logos/groq.svg", 16., muted.into()).into_any_element();
        }
        Some("xai") => return mono_logo_svg("logos/xai.svg", 16., muted.into()).into_any_element(),
        Some("ollama") => {
            return mono_logo_svg("logos/ollama.svg", 16., muted.into()).into_any_element();
        }
        Some("managed_local") => return icon(I::HardDrives, 16.).into_any_element(),
        _ => {}
    }
    icon(I::Plug, 16.).into_any_element()
}

pub(super) fn text_width(text: &str, size: f32, weight: FontWeight, window: &Window) -> f32 {
    let mut font = ui_font();
    font.weight = weight;
    let run = TextRun {
        len: text.len(),
        font,
        color: window.text_style().color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(text.to_owned().into(), px(size), &[run], None)
            .width,
    )
}
