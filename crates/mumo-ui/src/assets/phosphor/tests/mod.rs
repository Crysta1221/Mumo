#[test]
fn renders_every_catalog_icon_in_each_bundled_weight() {
    let catalog: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../assets/data/phosphor-selection.json"
    ))
    .unwrap();
    let options = resvg::usvg::Options::default();
    for weight in ["regular", "bold", "fill", "light"] {
        for entry in catalog["icons"].as_array().unwrap() {
            let code = entry["properties"]["code"].as_u64().unwrap();
            let path = format!("{weight}/{code:x}.svg");
            let data = super::load(&path).unwrap_or_else(|| panic!("missing {path}"));
            let tree = resvg::usvg::Tree::from_data(&data, &options, &Default::default())
                .unwrap_or_else(|error| panic!("invalid {path}: {error}"));
            assert!(!tree.root().children().is_empty(), "empty {path}");
        }
    }
}
