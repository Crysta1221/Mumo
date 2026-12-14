use super::Model;
use mumo_core::storage::{Mode, SettingsFile};
use serde_json::{Value, json};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Translate,
    Talk,
    Learn,
    Snapshot,
}

impl Role {
    pub(crate) const ALL: [Self; 4] = [Self::Translate, Self::Talk, Self::Learn, Self::Snapshot];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Translate => "translate",
            Self::Talk => "talk",
            Self::Learn => "learn",
            Self::Snapshot => "snapshot",
        }
    }

    fn mode(self) -> Option<Mode> {
        match self {
            Self::Translate => Some(Mode::Translate),
            Self::Talk => Some(Mode::Talk),
            Self::Learn => Some(Mode::Learn),
            Self::Snapshot => None,
        }
    }
}

pub(crate) fn role_pin(settings: &SettingsFile, role: Role) -> Option<&str> {
    settings
        .extra
        .get("roleModels")
        .and_then(|roles| roles.get(role.key()))
        .and_then(Value::as_str)
        .filter(|pin| !pin.is_empty())
}

pub(crate) fn role_allows(model: &Model, role: Role) -> bool {
    role.mode().is_none_or(|mode| model.usable_in(mode))
}

pub(crate) fn set_role_pin(settings: &mut SettingsFile, role: Role, reference: Option<String>) {
    let roles = settings
        .extra
        .entry("roleModels".into())
        .or_insert_with(|| json!({}));
    if let Some(roles) = roles.as_object_mut() {
        match reference {
            Some(reference) => {
                roles.insert(role.key().into(), json!(reference));
            }
            None => {
                roles.remove(role.key());
            }
        }
    }
}
