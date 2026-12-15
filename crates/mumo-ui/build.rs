use std::{collections::BTreeMap, env, fmt::Write, fs, path::Path};

fn main() {
    let path = "../../assets/data/phosphor-selection.json";
    println!("cargo:rerun-if-changed={path}");
    let file: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let mut glyphs = BTreeMap::new();
    for icon in file["icons"].as_array().unwrap() {
        let properties = &icon["properties"];
        let code = char::from_u32(properties["code"].as_u64().unwrap() as u32).unwrap();
        for name in properties["name"].as_str().unwrap().split(", ") {
            let name: String = name
                .split('-')
                .filter_map(|part| {
                    let mut chars = part.chars();
                    Some(chars.next()?.to_ascii_uppercase().to_string() + chars.as_str())
                })
                .collect();
            assert!(!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric()));
            if let Some(existing) = glyphs.insert(name.clone(), code) {
                assert_eq!(existing, code, "conflicting glyphs for {name}");
            }
        }
    }

    let mut generated =
        String::from("#[derive(Clone, Copy, Debug, Eq, PartialEq)]\npub enum PhosphorIcon {\n");
    for name in glyphs.keys() {
        writeln!(generated, "    {},", variant(name)).unwrap();
    }
    generated.push_str(
        "}\nimpl PhosphorIcon {\n    pub const fn glyph(self) -> char {\n        match self {\n",
    );
    for (name, code) in &glyphs {
        writeln!(
            generated,
            "            Self::{} => {:?},",
            variant(name),
            code
        )
        .unwrap();
    }
    generated.push_str("        }\n    }\n    pub fn from_pascal_name(name: &str) -> Option<Self> {\n        Some(match name {\n");
    for name in glyphs.keys() {
        writeln!(
            generated,
            "            {name:?} => Self::{},",
            variant(name)
        )
        .unwrap();
    }
    generated.push_str("            _ => return None,\n        })\n    }\n}\n");
    let out = env::var_os("OUT_DIR").unwrap();
    fs::write(Path::new(&out).join("phosphor.rs"), generated).unwrap();
    build_ui_text(Path::new(&out));
}

fn variant(name: &str) -> String {
    if name.as_bytes()[0].is_ascii_digit() || matches!(name, "Self") {
        format!("Icon{name}")
    } else {
        name.to_owned()
    }
}

fn build_ui_text(out: &Path) {
    let locales_root = Path::new("locales");
    println!("cargo:rerun-if-changed=locales");
    println!("cargo:rerun-if-env-changed=MUMO_UI_LOCALE");

    let mut base_messages = BTreeMap::new();
    let base_dir = locales_root.join("ja");
    read_catalog(&base_dir, "", &mut base_messages);
    let base_name = read_locale_name(&base_dir, "ja");

    let mut extra_ids = Vec::new();
    for entry in fs::read_dir(locales_root).unwrap() {
        let entry = entry.unwrap();
        if !entry.file_type().unwrap().is_dir() {
            continue;
        }
        let id = entry.file_name().to_str().unwrap().to_owned();
        assert!(
            !id.is_empty() && id.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'-'),
            "locale directory name must be a valid language tag: {id}"
        );
        if id != "ja" {
            extra_ids.push(id);
        }
    }
    extra_ids.sort();

    let mut locale_entries: Vec<(String, String, Vec<String>)> = Vec::new();
    let keys: Vec<String> = base_messages.keys().cloned().collect();
    let base_values: Vec<String> = base_messages.values().cloned().collect();
    locale_entries.push(("ja".to_owned(), base_name, base_values));

    for id in extra_ids {
        let dir = locales_root.join(&id);
        let name = read_locale_name(&dir, &id);
        let mut translated = BTreeMap::new();
        read_catalog(&dir, "", &mut translated);
        let mut merged = base_messages.clone();
        let mut missing_count = 0usize;
        for key in base_messages.keys() {
            if !translated.contains_key(key) {
                missing_count += 1;
                if missing_count <= 10 {
                    println!("cargo:warning=missing UI translation key {key:?} in locale {id:?}");
                }
            }
        }
        if missing_count > 10 {
            println!(
                "cargo:warning=... and {} more missing UI translation keys in locale {id:?}",
                missing_count - 10
            );
        }
        for (key, value) in translated {
            let slot = merged
                .get_mut(&key)
                .unwrap_or_else(|| panic!("unknown key {key} in locale {id}"));
            *slot = value;
        }
        locale_entries.push((id, name, merged.into_values().collect()));
    }

    let default_locale = env::var("MUMO_UI_LOCALE").unwrap_or_else(|_| "ja".to_owned());
    let default_index = locale_entries
        .iter()
        .position(|(id, _, _)| id.eq_ignore_ascii_case(&default_locale))
        .unwrap_or(0);

    let mut generated = String::new();
    writeln!(
        generated,
        "#[derive(Clone, Copy, Debug, Eq, PartialEq)]\npub struct LocaleMeta {{\n    pub id: &'static str,\n    pub name: &'static str,\n}}\n"
    )
    .unwrap();
    writeln!(generated, "pub const DEFAULT_LOCALE_INDEX: usize = {default_index};").unwrap();
    writeln!(generated, "pub const KEY_COUNT: usize = {};", keys.len()).unwrap();
    generated.push_str("pub const LOCALES: &[LocaleMeta] = &[\n");
    for (id, name, _) in &locale_entries {
        writeln!(generated, "    LocaleMeta {{ id: {id:?}, name: {name:?} }},").unwrap();
    }
    generated.push_str("];\n\n");

    generated.push_str("pub(crate) const TABLES: &[&[&str; KEY_COUNT]] = &[\n");
    for (_, _, values) in &locale_entries {
        generated.push_str("    &[\n");
        for value in values {
            writeln!(generated, "        {value:?},").unwrap();
        }
        generated.push_str("    ],\n");
    }
    generated.push_str("];\n\n");

    generated.push_str("pub const KEYS: &[&str; KEY_COUNT] = &[\n");
    for key in &keys {
        writeln!(generated, "    {key:?},").unwrap();
    }
    generated.push_str("];\n\n");

    generated.push_str(
        r#"pub const fn resolve_key(key: &str) -> usize {
    let key_bytes = key.as_bytes();
    let mut lo = 0usize;
    let mut hi = KEYS.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let mid_bytes = KEYS[mid].as_bytes();
        let min_len = if key_bytes.len() < mid_bytes.len() {
            key_bytes.len()
        } else {
            mid_bytes.len()
        };
        let mut i = 0usize;
        let mut cmp = 0i8;
        while i < min_len {
            if key_bytes[i] < mid_bytes[i] {
                cmp = -1;
                break;
            } else if key_bytes[i] > mid_bytes[i] {
                cmp = 1;
                break;
            }
            i += 1;
        }
        if cmp == 0 {
            if key_bytes.len() < mid_bytes.len() {
                cmp = -1;
            } else if key_bytes.len() > mid_bytes.len() {
                cmp = 1;
            }
        }
        if cmp == 0 {
            return mid;
        } else if cmp < 0 {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    panic!("unknown UI translation key")
}

"#,
    );

    generated.push_str("#[macro_export]\nmacro_rules! ui_key {\n");
    for (index, key) in keys.iter().enumerate() {
        writeln!(generated, "    ({key:?}) => {{ {index}usize }};").unwrap();
    }
    generated.push_str("}\n\n");

    generated.push_str("#[macro_export]\nmacro_rules! ui_text {\n");
    for (index, key) in keys.iter().enumerate() {
        writeln!(generated, "    ({key:?}) => {{ $crate::i18n::lookup({index}usize) }};").unwrap();
    }
    generated.push_str("}\n");

    fs::write(out.join("ui_text.rs"), generated).unwrap();
}

fn read_locale_name(directory: &Path, fallback_id: &str) -> String {
    let meta_path = directory.join("locale.json");
    if !meta_path.exists() {
        return fallback_id.to_owned();
    }
    println!("cargo:rerun-if-changed={}", meta_path.display());
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&meta_path).unwrap())
        .unwrap_or_else(|error| panic!("{}: {error}", meta_path.display()));
    value
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(fallback_id)
        .to_owned()
}

fn read_catalog(directory: &Path, prefix: &str, messages: &mut BTreeMap<String, String>) {
    println!("cargo:rerun-if-changed={}", directory.display());
    let files =
        fs::read_dir(directory).unwrap_or_else(|error| panic!("{}: {error}", directory.display()));
    for file in files {
        let file = file.unwrap();
        let path = file.path();
        if file.file_type().unwrap().is_dir() {
            let folder = file.file_name();
            let folder = folder.to_str().unwrap();
            read_catalog(&path, &format!("{prefix}{folder}."), messages);
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("json") {
            let group = path.file_stem().unwrap().to_str().unwrap();
            if prefix.is_empty() && group == "locale" {
                continue;
            }
            println!("cargo:rerun-if-changed={}", path.display());
            let entries: BTreeMap<String, String> =
                serde_json::from_slice(&fs::read(&path).unwrap())
                    .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            for (key, value) in entries {
                let key = format!("{prefix}{group}.{key}");
                assert!(
                    messages.insert(key.clone(), value).is_none(),
                    "duplicate UI message {key}"
                );
            }
        }
    }
}
