use super::*;

#[test]
fn marketplace_variants_follow_the_saved_side_and_legacy_selection() {
    let pack = "open-vsx:test/color-pack";
    let light_id = format!("{pack}/light.json");
    let dark_id = format!("{pack}/dark.json");
    let alternate_id = format!("{pack}/alternate.json");
    let variant = |id: String, side: &str, background: &str| {
        let json = json!({
            "name": &id,
            "type": side,
            "colors": { "editor.background": background, "editor.foreground": "#aabbcc" }
        });
        let mut theme = parse_theme(&json.to_string(), None).unwrap().theme;
        theme.id = id;
        theme
    };
    let light = variant(light_id, "light", "#eeeeee");
    let dark = variant(dark_id, "dark", "#101010");
    let alternate = variant(alternate_id.clone(), "dark", "#303035");
    let mut settings = SettingsFile::default();
    settings.extra.insert("themeId".into(), json!(dark.id));
    settings
        .extra
        .insert("customThemes".into(), json!([light, dark, alternate]));

    assert_eq!(
        theme_palette(&settings, ColorScheme::Light).content,
        Color::new(0xeeeeee)
    );
    assert_eq!(
        theme_palette(&settings, ColorScheme::Dark).content,
        Color::new(0x101010)
    );

    set_marketplace_option(&mut settings, pack, "dark", alternate_id);
    assert_eq!(
        theme_palette(&settings, ColorScheme::Dark).content,
        Color::new(0x303035)
    );
    assert_eq!(
        theme_palette(&settings, ColorScheme::Light).content,
        Color::new(0xeeeeee)
    );
}
