use super::Model;
use mumo_core::storage::SettingsFile;

pub(crate) use mumo_core::storage::config::ModelRole as Role;

pub(crate) fn role_pin(settings: &SettingsFile, role: Role) -> Option<&str> {
    settings
        .model_settings()
        .pin(role)
        .filter(|pin| !pin.is_empty())
}

pub(crate) fn role_allows(model: &Model, role: Role) -> bool {
    role.mode().is_none_or(|mode| model.usable_in(mode))
}

pub(crate) fn set_role_pin(settings: &mut SettingsFile, role: Role, reference: Option<String>) {
    settings.set_role_pin(role, reference);
}
