use serde_json::Value;

use crate::byok::http::is_local_url;
use crate::byok::ollama_template::is_plamo_ollama_model;
use crate::byok::providers;
use crate::byok::types::{DiscoveredModel, ModelModalities, ProviderKind};

fn catalog() -> &'static Value {
    static CATALOG: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../assets/data/model-modalities.json"
        ))
        .expect("bundled model metadata must be valid JSON")
    });
    &CATALOG
}

pub fn gemini_speech_models() -> impl Iterator<Item = &'static str> {
    catalog()["providers"]["gemini"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, m)| m["speechSynthesis"] == true && m["lifecycle"] != "retired")
        .map(|(id, _)| id.as_str())
}

fn catalog_model(kind: ProviderKind, base_url: &str, id: &str) -> Option<&'static Value> {
    let url = reqwest::Url::parse(base_url).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    let provider = providers::catalog_provider(kind, url.host_str()?)?;
    catalog()["providers"][provider].get(id)
}

fn read_modality_list(value: &Value) -> Option<Vec<String>> {
    let values = value.as_array()?;
    values
        .iter()
        .map(|item| item.as_str().map(str::to_ascii_lowercase))
        .collect()
}

fn advertised_speech(model: &Value) -> Option<bool> {
    const FIELDS: &[&str] = &[
        "speechSynthesis",
        "speech_synthesis",
        "textToSpeech",
        "text_to_speech",
    ];
    FIELDS
        .iter()
        .find_map(|field| {
            model
                .get(*field)
                .or_else(|| model.get("capabilities")?.get(*field))
                .and_then(Value::as_bool)
        })
        .or_else(|| {
            model
                .get("capabilities")
                .and_then(Value::as_array)
                .and_then(|caps| {
                    caps.iter()
                        .any(|cap| {
                            matches!(
                                cap.as_str(),
                                Some("text_to_speech" | "speech_synthesis" | "tts")
                            )
                        })
                        .then_some(true)
                })
        })
        .or_else(|| {
            model
                .get("supportedGenerationMethods")
                .and_then(Value::as_array)
                .and_then(|methods| {
                    methods
                        .iter()
                        .any(|method| method.as_str() == Some("synthesizeSpeech"))
                        .then_some(true)
                })
        })
}

pub(super) fn classify_model(
    kind: ProviderKind,
    base_url: &str,
    id: &str,
    advertised: Option<&Value>,
) -> ModelModalities {
    let catalog = catalog_model(kind, base_url, id);
    // Ollama versions without modality data still expose the documented text-only model.
    let local_plamo = kind == ProviderKind::Ollama && is_plamo_ollama_model(id);
    let read = |direction: &str, field: &str, camel_field: &str| {
        let advertised = advertised.and_then(|model| {
            let read_field = |value: &Value| {
                value
                    .get(field)
                    .or_else(|| value.get(camel_field))
                    .and_then(read_modality_list)
            };
            model
                .get("architecture")
                .and_then(read_field)
                .or_else(|| {
                    model
                        .get("modalities")
                        .and_then(|value| value.get(direction))
                        .and_then(read_modality_list)
                })
                .or_else(|| read_field(model))
        });
        match advertised {
            Some(modes) => (modes, true),
            None => (
                catalog
                    .and_then(|model| model.get(direction))
                    .and_then(read_modality_list)
                    .unwrap_or_else(|| {
                        if local_plamo {
                            vec!["text".into()]
                        } else {
                            Vec::new()
                        }
                    }),
                false,
            ),
        }
    };
    let (mut input, input_advertised) = read("input", "input_modalities", "inputModalities");
    let (mut output, output_advertised) = read("output", "output_modalities", "outputModalities");
    let speech_advertised = advertised.and_then(advertised_speech);
    let speech_synthesis = speech_advertised
        .or_else(|| catalog.and_then(advertised_speech))
        .unwrap_or(false);
    if speech_synthesis {
        if input.is_empty() {
            input.push("text".into());
        }
        if !output.iter().any(|mode| mode == "audio") {
            output.push("audio".into());
        }
    }

    let lifecycle = advertised
        .and_then(|model| {
            model
                .get("lifecycle")
                .or_else(|| model.get("status"))
                .and_then(Value::as_str)
                .filter(|status| matches!(*status, "active" | "deprecated" | "retired"))
                .or_else(|| {
                    (model.get("deprecated").and_then(Value::as_bool) == Some(true))
                        .then_some("deprecated")
                })
        })
        .or_else(|| {
            catalog
                .and_then(|model| model.get("lifecycle"))
                .and_then(Value::as_str)
        });
    let supports_generate = kind != ProviderKind::Gemini
        || advertised
            .and_then(|model| model.get("supportedGenerationMethods"))
            .and_then(Value::as_array)
            .is_none_or(|methods| {
                methods
                    .iter()
                    .any(|method| method.as_str() == Some("generateContent"))
            });

    let retired = matches!(lifecycle, Some("deprecated" | "retired"));
    // Nothing says what the model returns, and a name proves nothing about it (a music generator lists
    // like any chat model), so it is neither usable nor ruled out until the user turns it on.
    let unverified = supports_generate && !retired && output.is_empty();
    let text_chat = supports_generate
        && !retired
        && input.iter().any(|mode| mode == "text")
        && !output.is_empty()
        && output.iter().all(|mode| mode == "text");
    let source = if input_advertised || output_advertised || speech_advertised.is_some() {
        Some("provider")
    } else if catalog.is_some() || local_plamo {
        Some("catalog")
    } else {
        None
    };
    ModelModalities {
        input,
        output,
        text_chat,
        speech_synthesis,
        unverified,
        source,
        lifecycle: lifecycle.map(str::to_owned),
    }
}

#[cfg(test)]
pub(super) fn enrich_model(
    id: String,
    display_name: Option<String>,
    context_window: Option<u64>,
    kind: ProviderKind,
    base_url: &str,
) -> DiscoveredModel {
    let modalities = classify_model(kind, base_url, &id, None);
    enrich_model_with_modalities(id, display_name, context_window, kind, base_url, modalities)
}

pub(super) fn enrich_model_with_modalities(
    id: String,
    display_name: Option<String>,
    context_window: Option<u64>,
    kind: ProviderKind,
    base_url: &str,
    modalities: ModelModalities,
) -> DiscoveredModel {
    let lower = id.to_ascii_lowercase();
    let is_local = kind == ProviderKind::Ollama || is_local_url(base_url);
    // Only Ollama's exact PLaMo 2 Modelfile requires a fixed translation-only system prompt.
    // Other models are never guessed from their name; users can mark them manually in settings.
    let translation_only = kind == ProviderKind::Ollama && is_plamo_ollama_model(&id);

    let mut capabilities = Vec::new();
    let mut recommended_for = Vec::new();

    if translation_only {
        capabilities.push("translate".to_string());
        if is_local {
            capabilities.push("local".to_string());
        }
        recommended_for.push("translate".to_string());
    } else {
        capabilities.push("translate".to_string());
        capabilities.push("talk".to_string());
        capabilities.push("learn".to_string());

        let is_fast = lower.contains("flash")
            || lower.contains("mini")
            || lower.contains("haiku")
            || lower.contains("nano")
            || lower.contains("instant")
            || lower.contains("8b")
            || lower.contains("lite")
            || lower.contains("luna")
            || lower.contains("hydrogen")
            || lower.contains("fast");

        let is_reasoning = lower.starts_with("o1")
            || lower.starts_with("o3")
            || lower.starts_with("o4")
            || lower.contains("reasoner")
            || lower.contains("thinking")
            || lower.contains("fable")
            || lower.contains("astra")
            || lower.contains("carbon")
            || lower.contains("argon")
            || lower.contains("-r1")
            || lower.contains("deepseek-r");

        let is_vision = lower.contains("vision")
            || lower.contains("gpt-4o")
            || lower.contains("gpt-4.1")
            || lower.contains("gpt-5")
            || lower.contains("gpt-6")
            || lower.contains("claude-3")
            || lower.contains("claude-4")
            || lower.contains("claude-5")
            || lower.contains("claude-fable")
            || lower.contains("claude-sonnet-")
            || lower.contains("claude-opus-")
            || lower.contains("claude-haiku-")
            || lower.contains("gemini-1.5")
            || lower.contains("gemini-2")
            || lower.contains("gemini-3")
            || lower.contains("gemini-4")
            || lower.contains("grok-2-vision")
            || lower.contains("grok-4")
            || lower.contains("gemma-4")
            || lower.contains("gemma4")
            || lower.contains("llava")
            || lower.contains("-vl");

        if is_fast {
            capabilities.push("fast".to_string());
        }
        if is_vision {
            capabilities.push("vision".to_string());
        }
        if is_reasoning {
            capabilities.push("reasoning".to_string());
        }
        if is_local {
            capabilities.push("local".to_string());
        }

        recommended_for.push("translate".to_string());
        if is_fast {
            recommended_for.push("talk".to_string());
            recommended_for.push("quick".to_string());
            if is_reasoning {
                recommended_for.push("learn".to_string());
            }
        } else {
            recommended_for.push("talk".to_string());
            recommended_for.push("learn".to_string());
        }
    }

    let name = display_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| id.clone());

    DiscoveredModel {
        id,
        name,
        capabilities,
        recommended_for,
        translation_only,
        context_window,
        modalities,
    }
}
