use super::*;

#[test]
fn keeps_unchanged_provider_results_in_the_full_translation() {
    let mut source = Patch::status("", 80);
    source.source = "Mumo".into();
    let built = [source.clone(), source.clone(), source];
    let translations = [Some("Mumo".into()), Some(" ".into()), None];
    let result = build_translated_patches(&built, &translations);
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].text, "Mumo");
}
