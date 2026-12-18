use super::*;
use gpui_kit::base::input::InputAccessibility;
use mumo_core::theme::ColorInput;

type ColorGroup = (usize, &'static [(ThemeToken, usize)]);

const GROUPS: &[ColorGroup] = &[
    (
        ui_key!("settings.appearance.colors.surfaces"),
        &[
            (
                ThemeToken::Background,
                ui_key!("settings.appearance.colors.background"),
            ),
            (
                ThemeToken::Content,
                ui_key!("settings.appearance.colors.content"),
            ),
            (
                ThemeToken::Card,
                ui_key!("settings.appearance.colors.card"),
            ),
            (
                ThemeToken::CardForeground,
                ui_key!("settings.appearance.colors.card_text"),
            ),
            (
                ThemeToken::Popover,
                ui_key!("settings.appearance.colors.popover"),
            ),
            (
                ThemeToken::PopoverForeground,
                ui_key!("settings.appearance.colors.popover_text"),
            ),
            (
                ThemeToken::Foreground,
                ui_key!("settings.appearance.colors.text"),
            ),
            (
                ThemeToken::Muted,
                ui_key!("settings.appearance.colors.muted"),
            ),
            (
                ThemeToken::MutedForeground,
                ui_key!("settings.appearance.colors.muted_text"),
            ),
            (
                ThemeToken::Border,
                ui_key!("settings.appearance.colors.border"),
            ),
        ],
    ),
    (
        ui_key!("settings.appearance.colors.controls"),
        &[
            (
                ThemeToken::InputBackground,
                ui_key!("settings.appearance.colors.input"),
            ),
            (
                ThemeToken::Input,
                ui_key!("settings.appearance.colors.input_border"),
            ),
            (
                ThemeToken::Ring,
                ui_key!("settings.appearance.colors.focus"),
            ),
            (
                ThemeToken::Primary,
                ui_key!("settings.appearance.colors.primary"),
            ),
            (
                ThemeToken::PrimaryForeground,
                ui_key!("settings.appearance.colors.primary_text"),
            ),
            (
                ThemeToken::PrimaryHover,
                ui_key!("settings.appearance.colors.primary_hover"),
            ),
            (
                ThemeToken::Secondary,
                ui_key!("settings.appearance.colors.secondary"),
            ),
            (
                ThemeToken::SecondaryForeground,
                ui_key!("settings.appearance.colors.secondary_text"),
            ),
            (
                ThemeToken::SecondaryHover,
                ui_key!("settings.appearance.colors.secondary_hover"),
            ),
            (
                ThemeToken::Accent,
                ui_key!("settings.appearance.colors.selection"),
            ),
            (
                ThemeToken::AccentForeground,
                ui_key!("settings.appearance.colors.selection_text"),
            ),
            (
                ThemeToken::Destructive,
                ui_key!("settings.appearance.colors.error"),
            ),
        ],
    ),
    (
        ui_key!("settings.appearance.colors.sidebar"),
        &[
            (
                ThemeToken::Sidebar,
                ui_key!("settings.appearance.colors.background"),
            ),
            (
                ThemeToken::SidebarForeground,
                ui_key!("settings.appearance.colors.text"),
            ),
            (
                ThemeToken::SidebarPrimary,
                ui_key!("settings.appearance.colors.primary"),
            ),
            (
                ThemeToken::SidebarPrimaryForeground,
                ui_key!("settings.appearance.colors.primary_text"),
            ),
            (
                ThemeToken::SidebarAccent,
                ui_key!("settings.appearance.colors.selection"),
            ),
            (
                ThemeToken::SidebarAccentForeground,
                ui_key!("settings.appearance.colors.selection_text"),
            ),
            (
                ThemeToken::SidebarBorder,
                ui_key!("settings.appearance.colors.border"),
            ),
            (
                ThemeToken::SidebarRing,
                ui_key!("settings.appearance.colors.focus"),
            ),
        ],
    ),
];

pub(super) struct ThemeColorInputs {
    fields: [Vec<Entity<InputState>>; 2],
    initial: [ThemePalette; 2],
}

fn side_index(scheme: ColorScheme) -> usize {
    usize::from(scheme.is_dark())
}

fn parse_color(value: &str) -> Result<Option<Color>, ()> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return u32::from_str_radix(hex, 16)
            .map(|value| Some(Color::new(value)))
            .map_err(|_| ());
    }
    Err(())
}

impl ThemeColorInputs {
    pub(super) fn new(theme: &Theme, window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let initial = [ColorScheme::Light, ColorScheme::Dark].map(|side| theme.palette(side));
        let fields = initial.map(|p| {
            GROUPS
                .iter()
                .flat_map(|(_, fields)| fields.iter())
                .map(|&(token, label)| {
                    let label = crate::i18n::lookup(label);
                    let field = cx.new(|cx| {
                        let mut field =
                            InputState::new(window, cx).default_value(p.get(token).to_string());
                        field.set_accessibility(
                            InputAccessibility::new(Some(gpui_kit::Role::TextInput))
                                .with_label(Some(label.into())),
                        );
                        field
                    });
                    cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            cx.notify();
                        }
                    })
                    .detach();
                    field
                })
                .collect()
        });
        Self { fields, initial }
    }

    pub(super) fn inputs(&self) -> impl Iterator<Item = &Entity<InputState>> {
        self.fields.iter().flatten()
    }

    pub(super) fn colors(
        &self,
        side: ColorScheme,
        strict: bool,
        cx: &Context<SettingsView>,
    ) -> Result<ColorInput, (&'static str, Entity<InputState>)> {
        let mut colors = ColorInput::new();
        let index = side_index(side);
        for (&(token, label), field) in GROUPS
            .iter()
            .flat_map(|(_, fields)| fields.iter())
            .zip(&self.fields[index])
        {
            match parse_color(&field.read(cx).value()) {
                Ok(Some(color)) if color != self.initial[index].get(token) => {
                    colors.insert(token, color);
                }
                Err(()) if strict => return Err((crate::i18n::lookup(label), field.clone())),
                _ => {}
            }
        }
        Ok(colors)
    }

    pub(super) fn render(
        &self,
        side: ColorScheme,
        preview: &ThemePalette,
        palette: &ThemePalette,
        cx: &Context<SettingsView>,
    ) -> Vec<AnyElement> {
        let mut inputs = self.fields[side_index(side)].iter();
        GROUPS
            .iter()
            .map(|(heading, fields)| {
                let heading = crate::i18n::lookup(*heading);
                let rows = fields.iter().zip(inputs.by_ref()).enumerate().map(
                    |(index, (&(token, label), input))| {
                        let color = preview.get(token);
                        let invalid = parse_color(&input.read(cx).value()).is_err();
                        group_row(palette, index > 0)
                            .min_h(px(42.))
                            .py(px(5.))
                            .child(row_copy(crate::i18n::lookup(label), None, palette))
                            .child(
                                div()
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(surface_border(palette))
                                    .bg(rgb(color.rgb())),
                            )
                            .child(
                                input_shell(palette, Input::new(input))
                                    .w(px(105.))
                                    .flex_shrink_0()
                                    .rounded(px(7.))
                                    .px(px(8.))
                                    .py(px(3.))
                                    .when(invalid, |field| {
                                        field.border_color(rgb(palette.destructive.rgb()))
                                    }),
                            )
                    },
                );
                settings_group(
                    section_heading()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(heading)),
                    group_surface(palette).children(rows),
                )
                .into_any_element()
            })
            .collect()
    }
}
