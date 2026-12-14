pub(crate) mod roles;
use crate::preferences;

use std::collections::{BTreeMap, HashMap, HashSet};

use mumo_core::{
    byok::{
        ProviderTarget, is_plamo_ollama_model, managed_local,
        models::reconcile_saved_model_modalities,
        types::{FetchModelsInput, ProviderKind},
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
mod tests {
    use super::*;
    use mumo_core::byok::types::AuthMode;
    use serde_json::json;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn conversation_history_preserves_message_order_and_only_active_quizzes() {
        let messages: Vec<ChatMessage> = serde_json::from_value(json!([
            {"role":"user", "id":"1", "mode":"talk", "text":"hello"},
            {"role":"assistant","id":"2","mode":"learn","reply":{"type":"quiz","kind":"fill","prompt":"old","answers":["a"],"explain":"","superseded":true}},
            {"role":"assistant","id":"3","mode":"learn","reply":{"type":"quiz","kind":"fill","prompt":"current","answers":["b"],"explain":""}},
            {"role":"assistant","id":"4","mode":"talk","reply":{"type":"answer","markdown":"next"}}
        ])).unwrap();
        let history = conversation_history(&messages);
        assert_eq!(history.len(), 3);
        assert_eq!(history[0].text, "hello");
        assert!(history[1].text.contains("current"));
        assert_eq!(history[2].text, "next");
    }

    fn temp_paths(suffix: &str) -> (PathBuf, AppPaths) {
        let root =
            std::env::temp_dir().join(format!("mumo-turn-config-{suffix}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = AppPaths::new(root.join("config"), root.join("local"));
        (root, paths)
    }

    #[test]
    fn local_model_label_strips_dirs_and_gguf() {
        assert_eq!(
            local_model_label("gguf/plamo-3-translate-2b-Q4_K_M.GGUF"),
            "plamo-3-translate-2b-Q4_K_M"
        );
        assert_eq!(local_model_label("nested\\model.gguf"), "model");
        assert_eq!(local_model_label("plain-name"), "plain-name");
    }

    #[test]
    fn merged_provider_ids_includes_disk_providers_missing_from_settings() {
        let (root, paths) = temp_paths("merge");
        let store = ProviderStore::new(&paths);
        let openai = ProviderFile::new(
            "openai".into(),
            "OpenAI".into(),
            "openai".into(),
            "https://api.openai.com/v1".into(),
        );
        let ollama = ProviderFile::new(
            "ollama".into(),
            "Ollama".into(),
            "ollama".into(),
            "http://localhost:11434".into(),
        );
        store.save(&openai).expect("save openai");
        store.save(&ollama).expect("save ollama");

        let mut settings = SettingsFile::default();
        settings
            .extra
            .insert("providerIds".into(), json!(["openai"]));
        let merged = merged_provider_ids(&store, &settings);
        assert_eq!(merged, vec!["openai".to_string(), "ollama".to_string()]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn fetch_models_input_tolerates_null_optional_fields() {
        let mut provider = ProviderFile::new(
            "lmstudio".into(),
            "LM Studio".into(),
            "openai_compat".into(),
            "http://localhost:1234/v1".into(),
        );
        provider.extra.insert("authMode".into(), Value::Null);
        provider.extra.insert("authHeaderName".into(), Value::Null);
        provider
            .extra
            .insert("authHeaderPrefix".into(), Value::Null);
        provider.extra.insert("customHeaders".into(), Value::Null);
        provider.extra.insert("queryParams".into(), Value::Null);

        let input =
            fetch_models_input(&provider).expect("fetch_models_input must ignore null fields");
        assert_eq!(input.provider_id, "lmstudio");
        assert_eq!(input.kind, ProviderKind::OpenaiCompat);
        assert_eq!(input.auth_mode, AuthMode::Default);
        assert!(input.custom_headers.is_empty());
        assert!(input.query_params.is_empty());
    }

    #[test]
    fn load_models_reclassifies_legacy_manual_and_plamo_ollama_models() {
        let (root, paths) = temp_paths("reclassify");
        let store = ProviderStore::new(&paths);

        let mut ollama = ProviderFile::new(
            "ollama".into(),
            "Ollama".into(),
            "ollama".into(),
            "http://localhost:11434".into(),
        );
        ollama.models = vec![
            json!({ "id": "mitmul/plamo-2-translate:latest", "name": "PLaMo 2" }),
            json!({ "id": "qwen3:8b", "name": "Qwen 3 8B" }),
            json!({ "id": "custom-local", "name": "Custom Local", "manual": true }),
        ];
        ollama
            .extra
            .insert("enabledModelIds".into(), json!(["qwen3:8b"]));
        ollama.extra.insert("authMode".into(), Value::Null);
        store.save(&ollama).expect("save ollama");

        let mut openai = ProviderFile::new(
            "openai".into(),
            "OpenAI".into(),
            "openai".into(),
            "https://api.openai.com/v1".into(),
        );
        openai.models = vec![json!({ "id": "gpt-4o-mini", "name": "GPT-4o mini" })];
        store.save(&openai).expect("save openai");

        let mut settings = SettingsFile::default();
        settings
            .extra
            .insert("providerIds".into(), json!(["openai"]));
        let models = load_models(&paths, &settings);

        let refs: Vec<_> = models.iter().map(|m| m.reference.as_str()).collect();
        assert!(
            refs.contains(&"openai:gpt-4o-mini"),
            "legacy OpenAI model should be reclassified from catalog: {refs:?}"
        );
        assert!(
            refs.contains(&"ollama:mitmul/plamo-2-translate:latest"),
            "Ollama PLaMo should classify as catalog translation-only: {refs:?}"
        );
        assert!(
            refs.contains(&"ollama:qwen3:8b"),
            "enabled unverified Ollama model should load: {refs:?}"
        );
        assert!(
            refs.contains(&"ollama:custom-local"),
            "manual Ollama model should load: {refs:?}"
        );

        let plamo = models
            .iter()
            .find(|m| m.reference == "ollama:mitmul/plamo-2-translate:latest")
            .expect("plamo");
        assert!(plamo.target.translation_only);
        assert!(!plamo.usable_in(Mode::Talk));
        assert!(plamo.usable_in(Mode::Translate));
        let _ = fs::remove_dir_all(root);
    }
}
