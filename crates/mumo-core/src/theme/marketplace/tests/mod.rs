use std::io::Write;

use zip::{ZipWriter, write::SimpleFileOptions};

use super::*;
use crate::theme::{Color, ColorScheme};

fn vsix(files: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, text) in files {
        writer
            .start_file(*path, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn imports_only_declared_color_themes_and_resolves_relative_includes() {
    let bytes = vsix(&[
        (
            "extension/package.json",
            r#"{"categories":["Themes","Snippets"],"main":"./code.js","contributes":{"themes":[{"label":"Example Light","uiTheme":"vs","path":"./themes/light.jsonc"},{"path":"../../outside.json"}],"iconThemes":[{"path":"ignored.json"}]}}"#,
        ),
        (
            "extension/themes/light.jsonc",
            r##"{ "include": "../base.json", "colors": { "sideBar.background": "#ffffff", }, }"##,
        ),
        (
            "extension/base.json",
            r##"{"colors":{"editor.background":"#f5f5f5","editor.foreground":"#181818","button.background":"#155a8a"}}"##,
        ),
        (
            "extension/code.js",
            "throw new Error('extension code should never execute');",
        ),
    ]);
    let imported = read_package(&bytes, "open-vsx:acme/example/", "Acme").unwrap();
    assert_eq!(imported.skipped, 1);
    assert_eq!(imported.themes.len(), 1);
    let theme = &imported.themes[0];
    assert_eq!(theme.id, "open-vsx:acme/example/themes/light.jsonc");
    assert_eq!(theme.name, "Example Light");
    assert_eq!(theme.author, "Acme");
    assert_eq!(
        theme.palette(ColorScheme::Light).content,
        Color::new(0xf5f5f5)
    );
}

#[test]
fn icon_only_packages_are_not_importable() {
    let bytes = vsix(&[(
        "extension/package.json",
        r#"{"categories":["Themes"],"contributes":{"iconThemes":[{"path":"./icons.json"}]}}"#,
    )]);
    assert!(read_package(&bytes, "open-vsx:acme/icons/", "Acme").is_err());
}

#[test]
fn auxiliary_themes_in_language_extensions_are_excluded() {
    let manifest: Manifest = serde_json::from_str(
            r#"{"categories":["Programming Languages","Themes"],"contributes":{"themes":[{"path":"./theme.json"}]}}"#,
        )
        .unwrap();
    assert!(!manifest.is_color_theme());
}
