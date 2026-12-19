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
    let restored: Theme = serde_json::from_value(serde_json::to_value(legacy).unwrap()).unwrap();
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
