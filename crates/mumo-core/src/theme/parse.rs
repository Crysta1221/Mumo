use serde_json::{Map, Value};
use std::path::Path;

use super::{
    Color, ColorInput, ColorScheme, Oklch, Theme, ThemeSource, ThemeToken,
    generate::{generator_parameters, resolve_side},
    oklch::composite,
};

type Raw = std::collections::BTreeMap<ThemeToken, (Color, f64)>;

pub struct ThemeImport {
    pub theme: Theme,
    pub warnings: Vec<String>,
}

pub fn parse_theme(text: &str, file_name: Option<&str>) -> Result<ThemeImport, String> {
    let text = strip_jsonc(text.trim_start_matches('\u{feff}'));
    let root: Value =
        serde_json::from_str(&text).map_err(|error| format!("JSON として読めません（{error}）"))?;
    let root = root
        .as_object()
        .ok_or("テーマファイルの中身がオブジェクトではありません")?;
    let colors = root.get("colors").and_then(Value::as_object);
    if let Some(colors) = colors
        && colors.keys().any(|key| key.contains('.'))
    {
        return parse_vscode(root, colors, file_name);
    }
    if !root.contains_key("colors") && root.get("tokenColors").is_some_and(Value::is_array) {
        return Err("UI の色（colors）がありません。tokenColors だけでは読み込めません".into());
    }
    parse_mumo(root, colors)
}

fn parse_mumo(
    root: &Map<String, Value>,
    colors: Option<&Map<String, Value>>,
) -> Result<ThemeImport, String> {
    let name = text(root, "name")
        .filter(|name| !name.is_empty())
        .ok_or("name（テーマ名）がありません")?;
    for key in ["author", "description"] {
        if root.contains_key(key) && text(root, key).is_none() {
            return Err(format!("{key} は文字列で書いてください"));
        }
    }
    let scheme = match root.get("type").and_then(Value::as_str) {
        Some("light") => Some(ColorScheme::Light),
        Some("dark") => Some(ColorScheme::Dark),
        None if !root.contains_key("type") => None,
        _ => return Err("type に light または dark を指定してください".into()),
    };
    let colors = colors.ok_or("colors（色の指定）がありません")?;
    let mut warnings = Vec::new();
    let (light, dark) = if ["light", "dark"]
        .into_iter()
        .any(|side| colors.get(side).is_some_and(Value::is_object))
    {
        let stray = colors
            .keys()
            .map(String::as_str)
            .filter(|key| !matches!(*key, "light" | "dark"))
            .collect::<Vec<_>>();
        if !stray.is_empty() {
            return Err(format!(
                "colors に light / dark と色のキーが混ざっています: {}",
                stray.join(", ")
            ));
        }
        let mut read = |side: &str| {
            let path = format!("colors.{side}");
            colors
                .get(side)
                .map(|value| {
                    let colors = value
                        .as_object()
                        .ok_or_else(|| format!("{path} はオブジェクトで書いてください"))?;
                    read_mumo_side(colors, &path, &mut warnings)
                })
                .transpose()
        };
        (read("light")?, read("dark")?)
    } else {
        let input = read_mumo_side(colors, "colors", &mut warnings)?;
        match scheme.unwrap_or_else(|| guess_scheme(input[&ThemeToken::Background])) {
            ColorScheme::Light => (Some(input), None),
            ColorScheme::Dark => (None, Some(input)),
        }
    };
    Ok(finish(
        name,
        ThemeSource::Mumo,
        text(root, "author").unwrap_or_default(),
        text(root, "description").unwrap_or_default(),
        (light, dark),
        warnings,
    ))
}

fn read_mumo_side(
    block: &Map<String, Value>,
    path: &str,
    warnings: &mut Vec<String>,
) -> Result<ColorInput, String> {
    let mut raw = Raw::new();
    let mut unknown = Vec::new();
    for (key, value) in block {
        if let Ok(token) = serde_json::from_value::<ThemeToken>(Value::String(key.clone())) {
            let color = value.as_str().and_then(|value| Color::parse_hex(value.trim()))
                .ok_or_else(|| format!("{path}.{key} の値 {value} は色として読めません（#rgb、#rgba、#rrggbb、#rrggbbaa）"))?;
            raw.insert(token, color);
        } else {
            unknown.push(key.as_str());
        }
    }
    for required in [
        ThemeToken::Background,
        ThemeToken::Foreground,
        ThemeToken::Primary,
    ] {
        if !raw.contains_key(&required) {
            return Err(format!(
                "{path} に {} がありません（background、foreground、primary は必須です）",
                required.name()
            ));
        }
    }
    if !unknown.is_empty() {
        warnings.push(format!(
            "{path} の未知のキーを無視しました: {}",
            unknown.join(", ")
        ));
    }
    Ok(opaque(raw, path, warnings))
}

fn opaque(raw: Raw, path: &str, warnings: &mut Vec<String>) -> ColorInput {
    let (background, alpha) = raw[&ThemeToken::Background];
    if alpha < 1. {
        warnings.push(format!("{path}.background の透明度は無視しました"));
    }
    raw.into_iter()
        .map(|(token, (color, alpha))| {
            let color = if token == ThemeToken::Background {
                background
            } else {
                composite(color, alpha, background)
            };
            (token, color)
        })
        .collect()
}

use ThemeToken::*;

const VSCODE_MAP: &[(ThemeToken, &[&str])] = &[
    (Background, &["sideBar.background", "editor.background"]),
    (Content, &["editor.background"]),
    (Foreground, &["editor.foreground", "foreground"]),
    (Card, &["editorWidget.background", "input.background"]),
    (CardForeground, &["editorWidget.foreground"]),
    (
        Popover,
        &[
            "menu.background",
            "quickInput.background",
            "editorWidget.background",
            "dropdown.background",
        ],
    ),
    (
        PopoverForeground,
        &["menu.foreground", "quickInput.foreground"],
    ),
    (
        Secondary,
        &["button.secondaryBackground", "list.hoverBackground"],
    ),
    (
        SecondaryForeground,
        &["button.secondaryForeground", "list.hoverForeground"],
    ),
    (PrimaryHover, &["button.hoverBackground"]),
    (SecondaryHover, &["button.secondaryHoverBackground"]),
    (
        Accent,
        &["list.activeSelectionBackground", "list.hoverBackground"],
    ),
    (AccentForeground, &["list.activeSelectionForeground"]),
    (
        MutedForeground,
        &["descriptionForeground", "editorLineNumber.foreground"],
    ),
    (
        Border,
        &[
            "panel.border",
            "editorGroup.border",
            "sideBar.border",
            "contrastBorder",
        ],
    ),
    (Input, &["input.border"]),
    (
        InputBackground,
        &["input.background", "dropdown.background"],
    ),
    (Ring, &["focusBorder"]),
    (Destructive, &["errorForeground", "editorError.foreground"]),
    (SidebarForeground, &["sideBar.foreground"]),
    (SidebarBorder, &["sideBar.border"]),
];

const VSCODE_PRIMARY: [(&str, Option<&str>); 6] = [
    ("button.background", Some("button.foreground")),
    ("focusBorder", None),
    (
        "activityBarBadge.background",
        Some("activityBarBadge.foreground"),
    ),
    ("progressBar.background", None),
    ("textLink.foreground", None),
    ("editorCursor.foreground", None),
];

fn parse_vscode(
    root: &Map<String, Value>,
    colors: &Map<String, Value>,
    file_name: Option<&str>,
) -> Result<ThemeImport, String> {
    let read = |key| {
        text(colors, key)
            .and_then(Color::parse_hex)
            .filter(|(_, alpha)| *alpha >= 0.05)
    };
    let (editor, _) =
        read("editor.background").ok_or("editor.background がないため背景色を決められません")?;
    let scheme = match text(root, "type").map(str::to_ascii_lowercase).as_deref() {
        Some("dark" | "vs-dark" | "hc" | "hc-black" | "hcdark") => ColorScheme::Dark,
        Some("light" | "vs" | "hc-light" | "hclight") => ColorScheme::Light,
        _ => guess_scheme(editor),
    };
    let mut warnings = Vec::new();
    if let Some(include) = text(root, "include") {
        warnings.push(format!(
            "include で参照している {include} は読み込めません。このファイルの色を使います"
        ));
    }
    let mut raw: Raw = VSCODE_MAP
        .iter()
        .filter_map(|(token, keys)| {
            keys.iter()
                .find_map(|key| read(key))
                .map(|color| (*token, color))
        })
        .collect();
    let mut candidates = VSCODE_PRIMARY
        .into_iter()
        .filter_map(|(key, on)| read(key).map(|color| (color, on.and_then(read))))
        .peekable();
    let fallback = candidates.peek().copied();
    let primary = candidates
        .find(|&((color, alpha), _)| Oklch::from_color(composite(color, alpha, editor)).c >= 0.04)
        .or(fallback);
    if let Some((color, on)) = primary {
        raw.insert(Primary, color);
        if let Some(on) = on {
            raw.insert(PrimaryForeground, on);
        }
    }
    let (foreground, primary) = if scheme.is_dark() {
        (0xd4d4d4, 0x0e639c)
    } else {
        (0x000000, 0x007acc)
    };
    raw.entry(Foreground)
        .or_insert((Color::new(foreground), 1.));
    raw.entry(Primary).or_insert((Color::new(primary), 1.));
    let background = raw[&Background];
    raw.insert(
        Background,
        (composite(background.0, background.1, editor), 1.),
    );
    let colors = opaque(raw, "colors", &mut warnings);
    let name = text(root, "name")
        .filter(|name| !name.is_empty())
        .or_else(|| file_name.and_then(vscode_name))
        .unwrap_or("インポートしたテーマ");
    let sides = match scheme {
        ColorScheme::Light => (Some(colors), None),
        ColorScheme::Dark => (None, Some(colors)),
    };
    Ok(finish(name, ThemeSource::VsCode, "", "", sides, warnings))
}

fn vscode_name(file_name: &str) -> Option<&str> {
    let file_name = file_name.rsplit(['/', '\\']).next()?;
    let lower = file_name.to_ascii_lowercase();
    let name = if lower.ends_with(".json") || lower.ends_with(".jsonc") {
        Path::new(file_name).file_stem()?.to_str()?
    } else {
        file_name
    }
    .trim();
    (!name.is_empty()).then_some(name)
}

fn text<'a>(root: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    root.get(key)?.as_str().map(str::trim)
}

fn guess_scheme(color: Color) -> ColorScheme {
    if Oklch::from_color(color).l < 0.6 {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    }
}

fn finish(
    name: &str,
    source: ThemeSource,
    author: &str,
    description: &str,
    (light, dark): (Option<ColorInput>, Option<ColorInput>),
    mut warnings: Vec<String>,
) -> ThemeImport {
    let light = light.map(|input| resolve_side(&input, ColorScheme::Light, &mut warnings));
    let dark = dark.map(|input| resolve_side(&input, ColorScheme::Dark, &mut warnings));
    let (native, palette) = if let Some(palette) = &dark {
        (ColorScheme::Dark, palette)
    } else {
        (
            ColorScheme::Light,
            light.as_ref().expect("one side must be defined"),
        )
    };
    if light.is_none() || dark.is_none() {
        let missing = if light.is_none() {
            ColorScheme::Light
        } else {
            ColorScheme::Dark
        };
        warnings.insert(
            0,
            format!(
                "{}側のみ定義されています。{}側はテーマの色相から自動で作ります",
                native.label(),
                missing.label(),
            ),
        );
    }
    ThemeImport {
        theme: Theme {
            id: String::new(),
            name: name.to_owned(),
            parameters: generator_parameters(palette, native),
            source: Some(source),
            author: author.to_owned(),
            description: description.to_owned(),
            dark: dark.unwrap_or_default(),
            light: light.unwrap_or_default(),
            light_overrides: ColorInput::new(),
            dark_overrides: ColorInput::new(),
        },
        warnings,
    }
}

pub fn strip_jsonc(text: &str) -> String {
    let mut uncommented = Vec::with_capacity(text.len());
    let mut bytes = text.bytes().peekable();
    let mut in_string = false;
    while let Some(byte) = bytes.next() {
        if in_string && byte == b'\\' {
            uncommented.push(byte);
            uncommented.extend(bytes.next());
            continue;
        }
        if !in_string && byte == b'/' {
            if bytes.next_if_eq(&b'/').is_some() {
                uncommented.extend(bytes.find(|byte| *byte == b'\n'));
                continue;
            }
            if bytes.next_if_eq(&b'*').is_some() {
                while let Some(byte) = bytes.next() {
                    if byte == b'*' && bytes.next_if_eq(&b'/').is_some() {
                        break;
                    }
                    if byte == b'\n' {
                        uncommented.push(byte);
                    }
                }
                uncommented.push(b' ');
                continue;
            }
        }
        if byte == b'"' {
            in_string = !in_string;
        }
        uncommented.push(byte);
    }
    let mut clean = Vec::with_capacity(uncommented.len());
    let mut bytes = uncommented.into_iter();
    let mut in_string = false;
    while let Some(byte) = bytes.next() {
        if in_string && byte == b'\\' {
            clean.push(byte);
            clean.extend(bytes.next());
            continue;
        }
        if byte == b'"' {
            in_string = !in_string;
        }
        if !in_string
            && byte == b','
            && matches!(
                bytes
                    .as_slice()
                    .iter()
                    .find(|byte| !byte.is_ascii_whitespace()),
                Some(b'}' | b']')
            )
        {
            continue;
        }
        clean.push(byte);
    }
    String::from_utf8(clean).expect("removing ASCII delimiters preserves UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Mode;
    use crate::theme::{contrast_ratio, mode_palette, space_palette};

    #[test]
    fn imports_jsonc_and_adjusts_the_surface_and_text_contrast() {
        let imported = parse_theme(
            r########"{
          // This is the frame color.
          "name": "試作 /* unchanged */",
          "colors": {
            "background": "#fff", "foreground": "#eee", "primary": "#fff8",
            "accent": "#fff", "border": "#fff", "input": "#fff", /* trailing */
          },
        }"########,
            None,
        )
        .expect("theme imports");
        assert_eq!(imported.theme.name, "試作 /* unchanged */");
        assert!(imported.theme.dark.is_empty());
        assert!(!imported.warnings.is_empty());
        let palette = imported.theme.palette(ColorScheme::Light);
        assert!(contrast_ratio(palette.foreground, palette.content) >= 4.5);
        assert!(contrast_ratio(palette.primary, palette.content) >= 3.);
        assert!(contrast_ratio(palette.border, palette.card) >= 1.25);
        assert!(contrast_ratio(palette.input, palette.card) >= 1.5);
        assert_ne!(imported.theme.palette(ColorScheme::Dark), palette);
    }

    #[test]
    fn vscode_prefers_a_vivid_primary_and_produces_a_persistable_theme() {
        let imported = parse_theme(
            r########"{
            "type": "dark", "colors": {
                "editor.background": "#202020", "editor.foreground": "#ddd",
                "button.background": "#909090", "focusBorder": "#6699ee"
            }
        }"########,
            Some("C:/Themes/Focus.json"),
        )
        .unwrap();
        assert_eq!(imported.theme.name, "Focus");
        let palette = imported.theme.palette(ColorScheme::Dark);
        assert_eq!(palette.primary.rgb(), 0x6699ee);
        let persisted = serde_json::to_value(&imported.theme).unwrap();
        let theme: Theme = serde_json::from_value(persisted).unwrap();
        assert_eq!(theme, imported.theme);
    }

    #[test]
    fn vscode_keeps_control_surfaces_separate_from_border_colors() {
        let imported = parse_theme(
            r##"{
                "type":"dark", "colors":{
                    "editor.background":"#24273a", "editor.foreground":"#cad3f5",
                    "input.background":"#363a4f", "input.border":"#00000000",
                    "dropdown.border":"#c6a0f6", "button.background":"#c6a0f6",
                    "button.foreground":"#181926", "button.hoverBackground":"#dac1f9",
                    "button.secondaryBackground":"#5b6078", "button.secondaryForeground":"#cad3f5",
                    "button.secondaryHoverBackground":"#6a708c"
                }
            }"##,
            None,
        )
        .unwrap();
        let palette = imported.theme.palette(ColorScheme::Dark);
        assert_eq!(palette.input_background, Color::new(0x363a4f));
        assert_ne!(palette.input, Color::new(0xc6a0f6));
        assert_eq!(palette.primary_hover, Color::new(0xdac1f9));
        assert_eq!(palette.secondary_hover, Color::new(0x6a708c));
        assert!(contrast_ratio(palette.secondary_foreground, palette.secondary_hover) >= 4.5);

        let mut legacy = imported.theme;
        for token in [InputBackground, PrimaryHover, SecondaryHover] {
            legacy.dark.remove(&token);
        }
        legacy.dark.insert(Input, Color::new(0xc6a0f6));
        let restored: Theme =
            serde_json::from_value(serde_json::to_value(legacy).unwrap()).unwrap();
        let restored = restored.palette(ColorScheme::Dark);
        assert_eq!(restored.content, palette.content);
        assert_eq!(restored.primary, palette.primary);
        assert_ne!(restored.input_background, restored.input);
    }

    #[test]
    fn space_and_mode_tokens_keep_their_own_colors() {
        let space = space_palette(ColorScheme::Light);
        let talk = mode_palette(Mode::Talk, ColorScheme::Light);
        assert_eq!(space.background.rgb(), 0xf1f5fb);
        assert_eq!(talk.card, talk.popover);
        assert_ne!(
            talk.primary,
            mode_palette(Mode::Learn, ColorScheme::Light).primary
        );
    }
}
