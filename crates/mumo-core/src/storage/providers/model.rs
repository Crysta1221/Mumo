//! Persisted model metadata, including fields unknown to this build.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::Value;

use crate::byok::types::{DiscoveredModel, ModelModalities};

use super::file::Stored;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderModalities {
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    input: Stored<Vec<Stored<String>>>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    output: Stored<Vec<Stored<String>>>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    text_chat: Stored<bool>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    speech_synthesis: Stored<bool>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    generation_supported: Stored<bool>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    unverified: Stored<bool>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    source: Stored<String>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    lifecycle: Stored<String>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

impl ProviderModalities {
    pub fn known_chat(&self) -> bool {
        // Preserve the existing distinction between a present source and an unknown source.
        self.source.is_non_null() && self.text_chat.get() == Some(&true)
    }

    pub fn speech_synthesis(&self) -> bool {
        self.speech_synthesis.get() == Some(&true)
    }

    pub fn generation_supported(&self) -> bool {
        self.generation_supported.get() != Some(&false)
    }

    pub fn unverified(&self) -> bool {
        self.unverified.get() == Some(&true)
    }

    pub fn source(&self) -> Option<&str> {
        self.source.get().map(String::as_str)
    }

    pub fn lifecycle(&self) -> Option<&str> {
        self.lifecycle.get().map(String::as_str)
    }

    pub fn supports_input(&self, modality: &str) -> bool {
        self.input.strings().any(|value| value == modality)
    }

    pub(crate) fn has_speech_synthesis(&self) -> bool {
        self.speech_synthesis.get().is_some()
    }

    pub(crate) fn set_speech_synthesis(&mut self, output: Vec<String>) {
        self.speech_synthesis = Stored::Typed(true);
        self.output.set_strings(output);
        self.text_chat = Stored::Typed(false);
        self.unverified = Stored::Typed(false);
    }

    fn keep_extensions(&mut self, previous: &Self) {
        for (key, value) in &previous.extra {
            self.extra
                .entry(key.clone())
                .or_insert_with(|| value.clone());
        }
    }
}

impl From<ModelModalities> for ProviderModalities {
    fn from(m: ModelModalities) -> Self {
        Self {
            input: Stored::Typed(m.input.into_iter().map(Stored::Typed).collect()),
            output: Stored::Typed(m.output.into_iter().map(Stored::Typed).collect()),
            text_chat: Stored::Typed(m.text_chat),
            speech_synthesis: Stored::Typed(m.speech_synthesis),
            generation_supported: m
                .generation_supported
                .map(Stored::Typed)
                .unwrap_or_default(),
            unverified: Stored::Typed(m.unverified),
            source: m
                .source
                .map(|s| Stored::Typed(s.to_owned()))
                .unwrap_or_default(),
            lifecycle: m.lifecycle.map(Stored::Typed).unwrap_or_default(),
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelRecord {
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    id: Stored<String>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    name: Stored<String>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    manual: Stored<bool>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    translation_only: Stored<bool>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    context_window: Stored<u64>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    capabilities: Stored<Vec<Stored<String>>>,
    #[serde(default, skip_serializing_if = "Stored::is_missing")]
    recommended_for: Stored<Vec<Stored<String>>>,
    #[serde(
        default,
        skip_serializing_if = "Stored::is_missing",
        deserialize_with = "modality_field"
    )]
    modalities: Stored<ProviderModalities>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

fn modality_field<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Stored<ProviderModalities>, D::Error> {
    let raw = Value::deserialize(deserializer)?;
    Ok(if raw.is_object() {
        Stored::Typed(ProviderModalities::deserialize(raw).map_err(de::Error::custom)?)
    } else {
        Stored::Raw(raw)
    })
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
enum ModelValue {
    Record(Box<ModelRecord>),
    Legacy(Value),
}

/// A saved model remains readable even when a newer or older app wrote unfamiliar metadata.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct ProviderModel(ModelValue);

impl<'de> Deserialize<'de> for ProviderModel {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from(Value::deserialize(deserializer)?))
    }
}

impl From<Value> for ProviderModel {
    fn from(value: Value) -> Self {
        if value.is_object()
            && let Ok(record) = ModelRecord::deserialize(&value)
        {
            return Self(ModelValue::Record(Box::new(record)));
        }
        Self(ModelValue::Legacy(value))
    }
}

impl From<DiscoveredModel> for ProviderModel {
    fn from(model: DiscoveredModel) -> Self {
        Self(ModelValue::Record(Box::new(ModelRecord {
            id: Stored::Typed(model.id),
            name: Stored::Typed(model.name),
            translation_only: Stored::Typed(model.translation_only),
            context_window: model
                .context_window
                .map_or(Stored::Raw(Value::Null), Stored::Typed),
            capabilities: Stored::Typed(
                model.capabilities.into_iter().map(Stored::Typed).collect(),
            ),
            recommended_for: Stored::Typed(
                model
                    .recommended_for
                    .into_iter()
                    .map(Stored::Typed)
                    .collect(),
            ),
            modalities: Stored::Typed(model.modalities.into()),
            ..ModelRecord::default()
        })))
    }
}

impl ProviderModel {
    pub fn manual_model(id: String) -> Self {
        Self(ModelValue::Record(Box::new(ModelRecord {
            name: Stored::Typed(id.clone()),
            id: Stored::Typed(id),
            manual: Stored::Typed(true),
            ..ModelRecord::default()
        })))
    }

    fn attributes(&self) -> Option<&ModelRecord> {
        match &self.0 {
            ModelValue::Record(record) => Some(record),
            ModelValue::Legacy(_) => None,
        }
    }

    pub fn id(&self) -> Option<&str> {
        self.attributes()?.id.get().map(String::as_str)
    }

    pub fn name(&self) -> Option<&str> {
        self.attributes()?.name.get().map(String::as_str)
    }

    pub fn manual(&self) -> bool {
        self.attributes().and_then(|m| m.manual.get()) == Some(&true)
    }

    pub fn translation_only(&self) -> bool {
        self.attributes().and_then(|m| m.translation_only.get()) == Some(&true)
    }

    pub fn modalities(&self) -> Option<&ProviderModalities> {
        self.attributes()?.modalities.get()
    }

    pub fn context_window(&self) -> Option<u64> {
        self.attributes()?.context_window.get().copied()
    }

    /// Refresh known discovery fields without dropping local preferences or future extensions.
    pub fn keep_saved_metadata(&mut self, previous: &Self) {
        let (ModelValue::Record(fresh), Some(saved)) = (&mut self.0, previous.attributes()) else {
            return;
        };
        if saved.manual.get() == Some(&true) {
            fresh.manual = Stored::Typed(true);
        } else {
            fresh.manual.fill_missing(&saved.manual);
        }
        for (key, value) in &saved.extra {
            fresh
                .extra
                .entry(key.clone())
                .or_insert_with(|| value.clone());
        }
        if let (Stored::Typed(fresh), Stored::Typed(saved)) =
            (&mut fresh.modalities, &saved.modalities)
        {
            fresh.keep_extensions(saved);
        }
    }

    /// Provider-specific classification fields can have arbitrary shapes at the API boundary.
    pub(crate) fn classification_metadata(&self) -> Value {
        let Some(record) = self.attributes() else {
            return Value::Null;
        };
        let mut data: serde_json::Map<String, Value> = [
            "architecture",
            "input_modalities",
            "inputModalities",
            "output_modalities",
            "outputModalities",
            "speechSynthesis",
            "speech_synthesis",
            "textToSpeech",
            "text_to_speech",
            "supportedGenerationMethods",
            "lifecycle",
            "status",
            "deprecated",
        ]
        .into_iter()
        .filter_map(|key| Some((key.to_owned(), record.extra.get(key)?.clone())))
        .collect();
        if !record.modalities.is_missing() {
            data.insert(
                "modalities".to_owned(),
                serde_json::to_value(&record.modalities).expect("stored metadata serializes"),
            );
        }
        if !record.capabilities.is_missing() {
            data.insert(
                "capabilities".to_owned(),
                serde_json::to_value(&record.capabilities).expect("stored metadata serializes"),
            );
        }
        Value::Object(data)
    }
}
