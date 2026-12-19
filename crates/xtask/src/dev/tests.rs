use super::*;

#[test]
fn ignores_setup_and_branding_but_keeps_app_inputs() {
    let root = Path::new("workspace");
    let triggers_build =
        |path: &str| affects_build(root, &Event::default().add_path(root.join(path)));

    assert!(!triggers_build("installer/locales/ja/installer.json"));
    assert!(!triggers_build("assets/branding"));
    assert!(!triggers_build("assets/branding/installer-background.png"));
    assert!(!triggers_build("assets/branding/readme-translation.svg"));
    assert!(triggers_build("assets/icons/app-128.png"));
    assert!(triggers_build("crates/mumo-ui/locales/ja/common.json"));
}

#[test]
fn moving_a_file_out_of_branding_can_affect_the_app() {
    let root = Path::new("workspace");
    let event = Event::default()
        .add_path(root.join("assets/branding/icon.png"))
        .add_path(root.join("assets/icons/app-128.png"));
    assert!(affects_build(root, &event));
}
