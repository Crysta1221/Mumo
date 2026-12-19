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
mod tests;
