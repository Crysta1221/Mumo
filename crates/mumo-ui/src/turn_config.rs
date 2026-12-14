pub(crate) mod roles;
use crate::preferences;

use std::collections::{BTreeMap, HashMap, HashSet};

use mumo_core::{
    byok::{
        ProviderTarget, is_plamo_ollama_model, managed_local,
        models::reconcile_saved_model_modalities,
        types::{FetchModelsInput, FetchModelsResult, ProviderKind},
    },
    harness::types::{
        Approach, ConversationTurnInput, DetailLevel, GlossaryEntryInput, LanguageSpecInput,
        LearnKind, LearnLevel, ModeExecConfig, ModeId, ModeTargetsInput, RunTurnInput,
    },
    language::{AUTO_SOURCE, LANGUAGES, find_language},
    paths::AppPaths,
    snapshot::state::{SnapshotModelOption, SnapshotSyncConfig},
    storage::{ChatMessage, Mode, ProviderFile, ProviderStore, SessionFile, SettingsFile},
    style::{AUTO_STYLE, PRESET_STYLES, custom_styles},
};
use serde_json::{Map, Value, json};

pub(crate) fn provider_display_name(provider: &ProviderFile) -> &str {
    if matches!(provider.name.as_str(), "ChatGPT" | "ChatGPT (OAuth)")
        && provider.extra.get("authMode").and_then(Value::as_str) == Some("oauth")
    {
        ui_text!("settings.providers.chatgpt_subscription")
    } else {
        &provider.name
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub reference: String,
    pub name: String,
    pub provider_name: String,
    pub kind: ProviderKind,
    pub raw_model_id: String,
    pub target: ProviderTarget,
    pub local_profile: Option<String>,
    pub supports_image: bool,
    pub supports_pdf: bool,
}

impl Model {
    pub fn usable_in(&self, mode: Mode) -> bool {
        mode == Mode::Translate || !self.target.translation_only
    }
}

/// Strip directory prefixes and the `.gguf` suffix from a managed-local filename for display.
pub fn local_model_label(file: &str) -> String {
    let tail = file.rsplit(['/', '\\']).next().unwrap_or(file);
    if tail.len() >= 5 && tail[tail.len() - 5..].eq_ignore_ascii_case(".gguf") {
        tail[..tail.len() - 5].to_owned()
    } else {
        tail.to_owned()
    }
}

/// Merge configured `providerIds` order with any extra provider files found on disk.
pub fn merged_provider_ids(store: &ProviderStore, settings: &SettingsFile) -> Vec<String> {
    let configured: Vec<String> = settings
        .extra
        .get("providerIds")
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default();
    let on_disk = store.list_ids().unwrap_or_default();
    let mut seen = HashSet::new();
    let mut merged = Vec::with_capacity(configured.len() + on_disk.len());
    for id in configured.into_iter().chain(on_disk) {
        if seen.insert(id.clone()) {
            merged.push(id);
        }
    }
    merged
}

pub fn load_models(paths: &AppPaths, settings: &SettingsFile) -> Vec<Model> {
    let store = ProviderStore::new(paths);
    let ids = merged_provider_ids(&store, settings);
    let local = managed_local::local_models_list(paths).unwrap_or_default();
    let mut models: Vec<_> = ids
        .iter()
        .filter(|id| id.as_str() != "mumo-local")
        .filter_map(|id| store.load(id).ok())
        .filter(|provider| provider.enabled)
        .flat_map(|provider| provider_models(&provider))
        .collect();
    models.extend(local.into_iter().map(|model| {
        let profile = serde_json::to_value(model.profile).unwrap_or_default();
        let translation_only = model.profile.translation_only()
            || contains(
                settings.extra.get("localTranslationOnlyModelIds"),
                &model.id,
            );
        let reference = format!("mumo-local:{}", model.id);
        let name = local_model_label(&model.file);
        let raw_model_id = model.id;
        let target = ProviderTarget {
            provider_id: "mumo-local".into(),
            kind: ProviderKind::ManagedLocal,
            base_url: String::new(),
            model: raw_model_id.clone(),
            auth_mode: Default::default(),
            auth_header_name: None,
            auth_header_prefix: None,
            custom_headers: Vec::new(),
            query_params: Vec::new(),
            translation_only,
        };
        Model {
            reference,
            name,
            provider_name: ui_text!("settings.providers.local_llm").into(),
            kind: ProviderKind::ManagedLocal,
            raw_model_id,
            target,
            local_profile: profile.as_str().map(str::to_owned),
            supports_image: false,
            supports_pdf: false,
        }
    }));
    models
}

fn copy_transport_fields(extra: &BTreeMap<String, Value>, target: &mut Map<String, Value>) {
    for key in [
        "authMode",
        "authHeaderName",
        "authHeaderPrefix",
        "customHeaders",
        "queryParams",
    ] {
        if let Some(value) = extra.get(key).filter(|value| !value.is_null()) {
            target.insert(key.to_owned(), value.clone());
        }
    }
}

/// Build a model-discovery request from a saved provider file, tolerating null optional fields.
pub fn fetch_models_input(provider: &ProviderFile) -> Option<FetchModelsInput> {
    let mut map = Map::new();
    map.insert("providerId".into(), Value::String(provider.id.clone()));
    map.insert("kind".into(), Value::String(provider.kind.clone()));
    map.insert("baseUrl".into(), Value::String(provider.base_url.clone()));
    copy_transport_fields(&provider.extra, &mut map);
    serde_json::from_value(Value::Object(map)).ok()
}

/// Keep the provider's order and metadata without losing manual opt-ins on matching IDs.
pub(crate) fn merge_discovered_models(
    saved: &[Value],
    fetched: Result<FetchModelsResult, String>,
) -> Result<Vec<Value>, String> {
    let fetched = fetched?;
    let mut positions = HashMap::new();
    let mut merged = Vec::with_capacity(fetched.models.len());
    for model in &fetched.models {
        let id = model.id.trim();
        if !id.is_empty()
            && let std::collections::hash_map::Entry::Vacant(slot) = positions.entry(id)
        {
            slot.insert(merged.len());
            merged.push(serde_json::to_value(model).map_err(|err| err.to_string())?);
        }
    }

    // A manual entry does not prove discovery succeeded. Leave the saved catalog intact.
    if merged.is_empty() {
        return Err(if saved.is_empty() {
            ui_text!("settings.models.models_page.model")
        } else {
            ui_text!("settings.providers.refresh_provider.empty_unchanged")
        }
        .to_owned());
    }

    for manual in saved.iter().filter(|model| model["manual"] == true) {
        let Some(id) = manual["id"]
            .as_str()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        else {
            continue;
        };
        let Some(&index) = positions.get(id) else {
            positions.insert(id, merged.len());
            merged.push(manual.clone());
            continue;
        };
        if let (Some(fresh), Some(saved)) = (merged[index].as_object_mut(), manual.as_object()) {
            for (key, value) in saved {
                fresh.entry(key).or_insert_with(|| value.clone());
            }
        }
    }
    Ok(merged)
}

/// Reclassify a provider's stored models without losing provider-advertised modalities.
pub fn classify_provider_models(provider: &ProviderFile) -> Vec<Option<Value>> {
    let Ok(kind) = serde_json::from_value::<ProviderKind>(Value::String(provider.kind.clone()))
    else {
        return vec![None; provider.models.len()];
    };
    reconcile_saved_model_modalities(kind, &provider.base_url, &provider.models)
}

fn provider_models(provider: &ProviderFile) -> Vec<Model> {
    let Ok(kind) = serde_json::from_value::<ProviderKind>(Value::String(provider.kind.clone()))
    else {
        return Vec::new();
    };
    if kind == ProviderKind::ManagedLocal {
        return Vec::new();
    }
    let modalities_list = classify_provider_models(provider);
    let mut seen = HashSet::new();
    provider
        .models
        .iter()
        .zip(modalities_list)
        .filter_map(|(model, reclassified)| {
            let id = model["id"].as_str()?.trim();
            if id.is_empty() || !seen.insert(id.to_owned()) {
                return None;
            }
            let modalities = reclassified.as_ref().unwrap_or(&model["modalities"]);
            let known_chat = !modalities["source"].is_null() && modalities["textChat"] == true;
            let unverified = modalities["unverified"] == true;
            let manual = model["manual"] == true;
            let enabled = if unverified && !manual {
                contains(provider.extra.get("enabledModelIds"), id)
            } else {
                !contains(provider.extra.get("disabledModelIds"), id)
            };
            if !enabled
                || (modalities["speechSynthesis"] == true && !known_chat)
                || !(known_chat || unverified || manual)
            {
                return None;
            }
            let translation_only = model["translationOnly"] == true
                || contains(provider.extra.get("translationOnlyModelIds"), id)
                || (kind == ProviderKind::Ollama && is_plamo_ollama_model(id));
            let inputs = modalities["input"].as_array();
            let supports_image = !translation_only
                && inputs.is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("image")));
            let supports_pdf = !translation_only
                && matches!(
                    kind,
                    ProviderKind::Gemini
                        | ProviderKind::Anthropic
                        | ProviderKind::AnthropicCompat
                        | ProviderKind::Openai
                        | ProviderKind::OpenaiCompat
                )
                && inputs.is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("pdf")));
            let mut target = match json!({
                "providerId": provider.id,
                "kind": provider.kind,
                "baseUrl": provider.base_url,
                "model": id,
                "translationOnly": translation_only,
            }) {
                Value::Object(map) => map,
                _ => return None,
            };
            copy_transport_fields(&provider.extra, &mut target);
            Some(Model {
                reference: format!("{}:{id}", provider.id),
                name: model["name"].as_str().unwrap_or(id).to_owned(),
                provider_name: provider_display_name(provider).to_owned(),
                kind,
                raw_model_id: id.to_owned(),
                target: serde_json::from_value(Value::Object(target)).ok()?,
                local_profile: None,
                supports_image,
                supports_pdf,
            })
        })
        .collect()
}

pub fn resolved_model<'a>(
    mode: Mode,
    models: &'a [Model],
    settings: &SettingsFile,
    session: Option<&SessionFile>,
    temporary: Option<&str>,
) -> Option<&'a Model> {
    let latest = session.and_then(|file| {
        file.messages
            .iter()
            .rev()
            .find_map(|message| match message {
                ChatMessage::Assistant {
                    mode: used,
                    model_ref,
                    reply: Some(_),
                    ..
                } if *used == mode => model_ref.as_deref(),
                _ => None,
            })
    });
    let pin = settings
        .extra
        .get("roleModels")
        .and_then(|pins| pins[mode.id()].as_str());
    let shared = settings.extra.get("model").and_then(Value::as_str);
    [temporary, latest, pin, shared]
        .into_iter()
        .flatten()
        .find_map(|reference| {
            models
                .iter()
                .find(|model| model.reference == reference && model.usable_in(mode))
        })
}

pub fn mode(value: ModeId) -> Mode {
    match value {
        ModeId::Translate => Mode::Translate,
        ModeId::Talk => Mode::Talk,
        ModeId::Learn => Mode::Learn,
    }
}

pub(crate) fn mode_id(mode: Mode) -> ModeId {
    match mode {
        Mode::Translate => ModeId::Translate,
        Mode::Talk => ModeId::Talk,
        Mode::Learn => ModeId::Learn,
    }
}

pub fn pair(settings: &SettingsFile, mode: Mode) -> (&str, &str) {
    let values = settings.extra.get(mode.id());
    let source = string(values, "source", AUTO_SOURCE);
    let target = string(
        values,
        "target",
        if mode == Mode::Learn {
            "英語"
        } else {
            "日本語"
        },
    );
    (source, target)
}

pub fn string<'a>(value: Option<&'a Value>, key: &str, fallback: &'a str) -> &'a str {
    value
        .and_then(|value| value[key].as_str())
        .unwrap_or(fallback)
}

pub fn bool_setting(value: Option<&Value>, key: &str, fallback: bool) -> bool {
    value
        .and_then(|value| value[key].as_bool())
        .unwrap_or(fallback)
}

fn contains(array: Option<&Value>, needle: &str) -> bool {
    array
        .and_then(Value::as_array)
        .is_some_and(|values| values.iter().any(|value| value.as_str() == Some(needle)))
}

fn conversation_history(messages: &[ChatMessage]) -> Vec<ConversationTurnInput> {
    messages
        .iter()
        .filter_map(|message| {
            let (role, text, mode) = match message {
                ChatMessage::User { mode, text, .. } => ("user", text.clone(), *mode),
                ChatMessage::Assistant {
                    mode,
                    reply: Some(reply),
                    ..
                } => {
                    let text = if reply["type"] == "quiz" {
                        if reply["superseded"] == true {
                            return None;
                        }
                        crate::message::quiz_history_text(reply)?
                    } else {
                        reply_text(reply)?.to_owned()
                    };
                    ("assistant", text, *mode)
                }
                ChatMessage::Assistant { reply: None, .. } => return None,
            };
            Some(ConversationTurnInput {
                role: role.into(),
                mode: mode_id(mode),
                text,
            })
        })
        .collect()
}

pub fn run_input(
    current: Mode,
    settings: &SettingsFile,
    text: String,
    messages: &[ChatMessage],
    mut get_model: impl FnMut(Mode) -> Option<Model>,
) -> RunTurnInput {
    let [translate, talk, learn] =
        Mode::ALL.map(|mode| exec_config(settings, mode, get_model(mode)));
    let common = settings.extra.get("common");
    RunTurnInput {
        explanation_language: mumo_core::harness::types::ExplanationLanguage::from_locale(
            crate::i18n::current_locale_id(),
        ),
        current_mode: mode_id(current),
        auto_mode: bool_setting(common, "autoMode", true),
        approach: if string(common, "approach", preferences::NATURAL) == preferences::LITERAL {
            Approach::Literal
        } else {
            Approach::Natural
        },
        detail: match string(common, "detail", preferences::STANDARD) {
            preferences::CONCISE => DetailLevel::Concise,
            preferences::DETAILED => DetailLevel::Detailed,
            _ => DetailLevel::Standard,
        },
        glossary_enabled: bool_setting(
            settings.extra.get(current.id()),
            "glossary",
            bool_setting(common, "glossary", true),
        ),
        glossary_entries: settings
            .extra
            .get("glossary")
            .cloned()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default(),
        text,
        attachment: None,
        document_passage_retry: false,
        document_context: None,
        change_language: None,
        change_language_eng: None,
        change_style_name: None,
        change_style_instruction: None,
        quote: None,
        history: conversation_history(messages),
        mode_targets: ModeTargetsInput {
            translate,
            talk,
            learn,
        },
        known_languages: LANGUAGES
            .iter()
            .map(|language| LanguageSpecInput {
                name: language.name.into(),
                english: language.english.into(),
                code: language.code.into(),
            })
            .collect(),
    }
}

fn exec_config(settings: &SettingsFile, mode: Mode, model: Option<Model>) -> ModeExecConfig {
    let values = settings.extra.get(mode.id());
    let (source, target) = pair(settings, mode);
    let style = string(values, "style", AUTO_STYLE);
    let style_instruction = style_instruction(settings, mode, model.as_ref());
    ModeExecConfig {
        provider: model.map(|model| model.target),
        source_lang: source.into(),
        source_lang_eng: find_language(source)
            .map_or(source, |language| language.english)
            .into(),
        target_lang: target.into(),
        target_lang_eng: find_language(target)
            .map_or(target, |language| language.english)
            .into(),
        target_lang_code: find_language(target)
            .map_or("", |language| language.code)
            .into(),
        style_name: style.into(),
        style_instruction,
        preserve_tokens: Some(
            string(values, "preserveTokens", preferences::ENABLED) != preferences::DISABLED,
        ),
        show_notes: string(values, "notes", preferences::ENABLED) != preferences::DISABLED,
        show_examples: Some(
            string(values, "examples", preferences::ENABLED) != preferences::DISABLED,
        ),
        talk_variants: Some(string(values, "variants", preferences::STANDARD).into()),
        learn_kind: Some(match string(values, "kind", preferences::CORRECTION) {
            preferences::EXPLAIN => LearnKind::Explain,
            preferences::DRILL => LearnKind::Drill,
            _ => LearnKind::Correction,
        }),
        learn_level: Some(match string(values, "level", preferences::BEGINNER) {
            preferences::INTERMEDIATE => LearnLevel::Intermediate,
            preferences::ADVANCED => LearnLevel::Advanced,
            _ => LearnLevel::Beginner,
        }),
        show_suggestion: Some(
            string(values, "suggestion", preferences::ENABLED) != preferences::DISABLED,
        ),
        reading_aid: Some(
            string(values, "readingAid", preferences::DISABLED) == preferences::ENABLED,
        ),
    }
}

/// The style instruction that the given mode would send, after local translation models override it.
pub fn style_instruction(
    settings: &SettingsFile,
    mode: Mode,
    model: Option<&Model>,
) -> Option<String> {
    let values = settings.extra.get(mode.id());
    let style = string(values, "style", AUTO_STYLE);
    let (_, target) = pair(settings, mode);
    let mut instruction = PRESET_STYLES
        .iter()
        .find(|preset| preset.name == style)
        .map(|preset| preset.instruction.to_owned())
        .or_else(|| {
            custom_styles(settings)
                .into_iter()
                .find(|item| item.name == style)
                .map(|item| item.instruction)
        });
    if let Some(model) = model
        && model.target.translation_only
        && !matches!(model.local_profile.as_deref(), Some("hunyuan" | "index"))
    {
        instruction = (model.local_profile.as_deref() == Some("plamo") && target == "日本語")
            .then(|| string(values, "japaneseForm", preferences::DEFAULT_JAPANESE_FORM).to_owned());
    }
    instruction.filter(|instruction| !instruction.trim().is_empty())
}

/// The model Snapshot uses: its own role, then the translate role, then the shared composer model.
pub fn snapshot_model<'a>(settings: &SettingsFile, models: &'a [Model]) -> Option<&'a Model> {
    let roles = settings.extra.get("roleModels");
    let pinned = |role: &str| {
        roles
            .and_then(|roles| roles.get(role))
            .and_then(Value::as_str)
    };
    let shared = settings.extra.get("model").and_then(Value::as_str);
    [pinned("snapshot"), pinned("translate"), shared]
        .into_iter()
        .flatten()
        .find_map(|reference| models.iter().find(|model| model.reference == reference))
}

/// The configuration the Snapshot controller expects, built from the translate settings.
pub fn snapshot_config(
    settings: &SettingsFile,
    models: &[Model],
    active: Option<&Model>,
) -> SnapshotSyncConfig {
    let values = settings.extra.get(Mode::Translate.id());
    let (source, target) = pair(settings, Mode::Translate);
    let source_language = find_language(source).filter(|_| source != AUTO_SOURCE);
    let target_language = find_language(target);
    let glossary_enabled = bool_setting(
        values,
        "glossary",
        bool_setting(settings.extra.get("common"), "glossary", true),
    );
    let glossary: Vec<GlossaryEntryInput> = if glossary_enabled {
        settings
            .extra
            .get("glossary")
            .cloned()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    SnapshotSyncConfig {
        enabled: settings
            .extra
            .get("snapshotEnabled")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        inpaint_enabled: settings
            .extra
            .get("snapshotInpaintEnabled")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        target: active.map(|model| model.target.clone()),
        targets_by_ref: models
            .iter()
            .map(|model| (model.reference.clone(), model.target.clone()))
            .collect::<HashMap<_, _>>(),
        active_model_ref: active.map(|model| model.reference.clone()),
        available_models: models
            .iter()
            .map(|model| SnapshotModelOption {
                ref_id: model.reference.clone(),
                name: model.name.clone(),
                provider_id: model.target.provider_id.clone(),
                provider_name: model.provider_name.clone(),
                kind: serde_json::to_value(model.target.kind)
                    .ok()
                    .and_then(|value| value.as_str().map(str::to_owned))
                    .unwrap_or_default(),
                translation_only: model.target.translation_only,
            })
            .collect(),
        source_lang_name: source.to_owned(),
        source_lang: source_language.map(|language| language.english.to_owned()),
        source_lang_code: source_language.map(|language| language.code.to_owned()),
        target_lang_name: target.to_owned(),
        target_lang: target_language
            .map_or_else(|| target.to_owned(), |language| language.english.to_owned()),
        target_lang_code: target_language
            .map_or_else(|| "ja".to_owned(), |language| language.code.to_owned()),
        style_instruction: style_instruction(settings, Mode::Translate, active),
        glossary,
        capture_hotkey: settings
            .extra
            .get("snapshotCaptureHotkey")
            .and_then(Value::as_str)
            .unwrap_or("Ctrl+Alt+T")
            .to_owned(),
        peek_hotkey: settings
            .extra
            .get("snapshotPeekHotkey")
            .and_then(Value::as_str)
            .unwrap_or("Ctrl+Alt+Space")
            .to_owned(),
    }
}

pub fn reply_text(reply: &Value) -> Option<&str> {
    [
        "text",
        "markdown",
        "improvedText",
        "cleanText",
        "question",
        "sourceText",
        "error",
    ]
    .into_iter()
    .find_map(|key| reply[key].as_str().filter(|text| !text.is_empty()))
}

#[cfg(test)]
mod tests;
