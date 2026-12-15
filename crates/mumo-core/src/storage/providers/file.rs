//! Typed provider settings with a compatibility-preserving JSON boundary.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::byok::types::{AuthMode, NameValuePair, ProviderKind, ProviderTransport};

use super::model::ProviderModel;

/// Preserve nulls, unknown enum variants and malformed legacy fields when an
/// unrelated setting changes. Absence must also round-trip as absence.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(untagged)]
pub(super) enum Stored<T> {
    #[default]
    #[serde(skip)]
    Missing,
    Typed(T),
    Raw(Value),
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Stored<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(match T::deserialize(&value) {
            Ok(value) => Self::Typed(value),
            Err(_) => Self::Raw(value),
        })
    }
}

impl<T> Stored<T> {
    pub(super) fn is_missing(&self) -> bool {
        matches!(self, Self::Missing)
    }

    pub(super) fn is_non_null(&self) -> bool {
        !matches!(self, Self::Missing | Self::Raw(Value::Null))
    }

    pub(super) fn get(&self) -> Option<&T> {
        match self {
            Self::Typed(value) => Some(value),
            _ => None,
        }
    }

    fn optional(&self) -> Option<Option<&T>> {
        match self {
            Self::Typed(value) => Some(Some(value)),
            Self::Missing | Self::Raw(Value::Null) => Some(None),
            Self::Raw(_) => None,
        }
    }
}

impl<T: Clone> Stored<T> {
    pub(super) fn fill_missing(&mut self, previous: &Self) {
        if self.is_missing() {
            self.clone_from(previous);
        }
    }
}

impl Stored<Vec<Stored<String>>> {
    pub(super) fn strings(&self) -> impl Iterator<Item = &str> {
        self.get()
            .into_iter()
            .flatten()
            .filter_map(|id| id.get().map(String::as_str))
    }

    pub(super) fn set_strings(&mut self, values: Vec<String>) {
        *self = Self::Typed(values.into_iter().map(Stored::Typed).collect());
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct StoredPair {
    name: String,
    value: String,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderConnectionStatus {
    Verified,
    Failed,
}

#[derive(Clone, Copy)]
pub enum ModelFlag {
    Enabled,
    Disabled,
    TranslationOnly,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderFile {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub enabled: bool,
    pub models: Vec<ProviderModel>,
    // The legacy provider format writes "apiKey": null; credentials stay in the keyring.
    #[serde(default, deserialize_with = "discard_credential")]
    api_key: Option<()>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    preset_id: Stored<String>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    auth_mode: Stored<AuthMode>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    auth_header_name: Stored<String>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    auth_header_prefix: Stored<String>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    custom_headers: Stored<Vec<StoredPair>>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    query_params: Stored<Vec<StoredPair>>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    enabled_model_ids: Stored<Vec<Stored<String>>>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    disabled_model_ids: Stored<Vec<Stored<String>>>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    translation_only_model_ids: Stored<Vec<Stored<String>>>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    last_connection_status: Stored<ProviderConnectionStatus>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    last_fetched_at: Stored<u64>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

fn discard_credential<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<()>, D::Error> {
    serde::de::IgnoredAny::deserialize(deserializer)?;
    Ok(None)
}

impl ProviderFile {
    pub fn new(id: String, name: String, kind: String, base_url: String) -> Self {
        Self {
            id,
            name,
            kind,
            base_url,
            enabled: true,
            ..Self::default()
        }
    }

    pub fn kind(&self) -> Option<ProviderKind> {
        ProviderKind::from_id(&self.kind)
    }

    pub fn preset_id(&self) -> Option<&str> {
        self.preset_id.get().map(String::as_str)
    }

    pub fn set_preset_id(&mut self, id: &str) {
        self.preset_id = Stored::Typed(id.into());
    }

    /// Missing/null auth is the historical default. Do not silently accept an unknown mode.
    pub fn auth_mode(&self) -> Option<AuthMode> {
        Some(self.auth_mode.optional()?.copied().unwrap_or_default())
    }

    pub fn connection_status(&self) -> Option<ProviderConnectionStatus> {
        self.last_connection_status.get().copied()
    }

    pub fn was_verified(&self) -> bool {
        match &self.last_connection_status {
            Stored::Typed(status) => *status == ProviderConnectionStatus::Verified,
            Stored::Raw(Value::String(_)) => false,
            _ => !self.last_fetched_at.is_missing(),
        }
    }

    pub fn record_connection_result(&mut self, fetched_at: Option<u64>) {
        self.last_connection_status = Stored::Typed(if let Some(time) = fetched_at {
            self.last_fetched_at = Stored::Typed(time);
            ProviderConnectionStatus::Verified
        } else {
            ProviderConnectionStatus::Failed
        });
    }

    pub fn enabled_model_ids(&self) -> impl Iterator<Item = &str> {
        self.enabled_model_ids.strings()
    }

    pub fn disabled_model_ids(&self) -> impl Iterator<Item = &str> {
        self.disabled_model_ids.strings()
    }

    pub fn translation_only_model_ids(&self) -> impl Iterator<Item = &str> {
        self.translation_only_model_ids.strings()
    }

    fn flag_ids(&mut self, flag: ModelFlag) -> &mut Stored<Vec<Stored<String>>> {
        match flag {
            ModelFlag::Enabled => &mut self.enabled_model_ids,
            ModelFlag::Disabled => &mut self.disabled_model_ids,
            ModelFlag::TranslationOnly => &mut self.translation_only_model_ids,
        }
    }

    pub fn set_model_flag(&mut self, flag: ModelFlag, id: &str, present: bool) {
        let flags = self.flag_ids(flag);
        if !matches!(flags, Stored::Typed(_)) {
            *flags = Stored::Typed(Vec::new());
        }
        if let Stored::Typed(ids) = flags {
            ids.retain(|value| value.get().is_none_or(|existing| existing != id));
            if present {
                ids.push(Stored::Typed(id.to_owned()));
            }
        }
    }

    pub fn clear_model_flags(&mut self, id: &str) {
        for flag in [
            ModelFlag::Enabled,
            ModelFlag::Disabled,
            ModelFlag::TranslationOnly,
        ] {
            if let Stored::Typed(ids) = self.flag_ids(flag) {
                ids.retain(|value| value.get().is_none_or(|existing| existing != id));
            }
        }
    }

    pub(crate) fn transport(&self) -> Option<ProviderTransport> {
        let pairs = |field: &Stored<Vec<StoredPair>>| {
            Some(
                field
                    .optional()?
                    .into_iter()
                    .flatten()
                    .map(|pair| NameValuePair {
                        name: pair.name.clone(),
                        value: pair.value.clone(),
                    })
                    .collect(),
            )
        };
        Some(ProviderTransport {
            provider_id: self.id.clone(),
            kind: self.kind()?,
            base_url: self.base_url.clone(),
            auth_mode: self.auth_mode()?,
            auth_header_name: self.auth_header_name.optional()?.cloned(),
            auth_header_prefix: self.auth_header_prefix.optional()?.cloned(),
            custom_headers: pairs(&self.custom_headers)?,
            query_params: pairs(&self.query_params)?,
        })
    }

    pub(crate) fn write_transport(&mut self, transport: &ProviderTransport) {
        fn update_pairs(field: &mut Stored<Vec<StoredPair>>, pairs: &[NameValuePair]) {
            let mut previous = field.get().into_iter().flatten();
            if pairs.iter().all(|pair| {
                previous
                    .next()
                    .is_some_and(|old| old.name == pair.name && old.value == pair.value)
            }) && previous.next().is_none()
                && field.get().is_some()
            {
                return;
            }
            let old = field.get().map_or(&[][..], Vec::as_slice);
            *field = Stored::Typed(
                pairs
                    .iter()
                    .map(|p| StoredPair {
                        name: p.name.clone(),
                        value: p.value.clone(),
                        extra: old
                            .iter()
                            .find(|old| old.name == p.name && old.value == p.value)
                            .map(|old| old.extra.clone())
                            .unwrap_or_default(),
                    })
                    .collect(),
            );
        }

        self.id.clone_from(&transport.provider_id);
        self.kind = transport.kind.id().into();
        self.base_url.clone_from(&transport.base_url);
        self.auth_mode = Stored::Typed(transport.auth_mode);
        self.auth_header_name = transport
            .auth_header_name
            .clone()
            .map(Stored::Typed)
            .unwrap_or_default();
        self.auth_header_prefix = transport
            .auth_header_prefix
            .clone()
            .map(Stored::Typed)
            .unwrap_or_default();
        update_pairs(&mut self.custom_headers, &transport.custom_headers);
        update_pairs(&mut self.query_params, &transport.query_params);
    }
}
