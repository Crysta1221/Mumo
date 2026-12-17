use mumo_core::storage::SettingsFile;
use serde_json::json;

pub(super) fn apply_draft(current: &mut SettingsFile, draft: &SettingsFile) {
    current.theme.clone_from(&draft.theme);
    for key in [
        "themeId",
        "uiLocale",
        "roleModels",
        "snapshotEnabled",
        "snapshotInpaintEnabled",
    ] {
        if let Some(value) = draft.extra.get(key) {
            current.extra.insert(key.into(), value.clone());
        } else {
            current.extra.remove(key);
        }
    }
    current
        .extra
        .insert("onboardingCompleted".into(), json!(true));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applying_draft_keeps_unrelated_fields() {
        let mut settings = SettingsFile {
            enter_to_send: true,
            ..Default::default()
        };
        settings
            .extra
            .insert("providerIds".into(), json!(["remote"]));
        settings
            .extra
            .insert("snapshotCaptureHotkey".into(), json!("Ctrl+F7"));
        let mut draft = SettingsFile {
            theme: "dark".into(),
            ..Default::default()
        };
        draft
            .extra
            .insert("roleModels".into(), json!({"translate": "remote:test"}));
        draft.extra.insert("snapshotEnabled".into(), json!(true));
        draft.extra.insert("uiLocale".into(), json!("en"));
        apply_draft(&mut settings, &draft);
        assert_eq!(settings.extra["uiLocale"], json!("en"));
        assert!(settings.enter_to_send);
        assert_eq!(settings.theme, "dark");
        assert_eq!(settings.extra["roleModels"], draft.extra["roleModels"]);
        assert_eq!(settings.extra["snapshotCaptureHotkey"], json!("Ctrl+F7"));
        assert_eq!(settings.extra["providerIds"], json!(["remote"]));
        assert_eq!(settings.extra["onboardingCompleted"], json!(true));
    }
}
