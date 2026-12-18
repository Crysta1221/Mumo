mod reply;
pub(crate) mod roles;

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use mumo_core::{
    byok::{
        MANAGED_LOCAL_PROVIDER_ID, ProviderTarget, is_plamo_ollama_model, managed_local,
        models::reconcile_saved_model_modalities,
        types::{AuthMode, FetchModelsInput, FetchModelsResult, ProviderKind, ProviderTransport},
    },
    harness::types::{
        ConversationTurnInput, LanguageSpecInput, ModeExecConfig, ModeId, ModeTargetsInput,
        RunTurnInput,
    },
    language::{AUTO_SOURCE, LANGUAGES, find_language},
    paths::AppPaths,
    snapshot::state::{SnapshotModelOption, SnapshotSyncConfig},
    storage::{
        ChatMessage, Mode, ProviderFile, ProviderModalities, ProviderModel, ProviderStore,
        SessionFile, SettingsFile, config::ModelRole,
    },
    style::{PRESET_STYLES, custom_styles},
};
use serde_json::Value;

pub(crate) fn provider_display_name(provider: &ProviderFile) -> &str {
    if matches!(provider.name.as_str(), "ChatGPT" | "ChatGPT (OAuth)")
        && provider.auth_mode() == Some(AuthMode::OAuth)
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
    tail.rsplit_once('.')
        .filter(|(_, ext)| ext.eq_ignore_ascii_case("gguf"))
        .map_or(tail, |(stem, _)| stem)
        .to_owned()
}

/// Merge configured `providerIds` order with any extra provider files found on disk.
pub fn merged_provider_ids(store: &ProviderStore, settings: &SettingsFile) -> Vec<String> {
    ordered_provider_ids(settings, store.list_ids().unwrap_or_default())
}

pub(crate) fn ordered_provider_ids(settings: &SettingsFile, on_disk: Vec<String>) -> Vec<String> {
    let configured: Vec<String> = settings
        .extra
        .get("providerIds")
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default();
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
    let providers: Vec<_> = merged_provider_ids(&store, settings)
        .into_iter()
        .filter(|id| id != MANAGED_LOCAL_PROVIDER_ID)
        .filter_map(|id| store.load(&id).ok())
        .collect();
    let local = managed_local::local_models_list(paths).unwrap_or_default();
    models_from_catalog(settings, &providers, &local)
}

/// Use the same selection rules for freshly loaded files and a view's cached catalog.
pub(crate) fn models_from_catalog(
    settings: &SettingsFile,
    providers: &[ProviderFile],
    local: &[managed_local::InstalledModel],
) -> Vec<Model> {
    let mut models: Vec<_> = providers
        .iter()
        .filter(|provider| provider.enabled && provider.id != MANAGED_LOCAL_PROVIDER_ID)
        .flat_map(provider_models)
        .collect();
    models.extend(local.iter().map(|model| {
        let profile = serde_json::to_value(model.profile).unwrap_or_default();
        let translation_only = model.profile.translation_only()
            || contains(
                settings.extra.get("localTranslationOnlyModelIds"),
                &model.id,
            );
        local_model(
            &model.id,
            local_model_label(&model.file),
            profile.as_str().map(str::to_owned),
            translation_only,
        )
    }));
    models
}

/// Managed-local picker entries share the same provider identity before and after installation.
pub(crate) fn local_model(
    id: &str,
    name: String,
    local_profile: Option<String>,
    translation_only: bool,
) -> Model {
    let reference = format!("{MANAGED_LOCAL_PROVIDER_ID}:{id}");
    let raw_model_id = id.to_owned();
    let target = ProviderTarget {
        provider_id: MANAGED_LOCAL_PROVIDER_ID.into(),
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
        local_profile,
        supports_image: false,
        supports_pdf: false,
    }
}

/// Never import an API key override or unknown fields from the saved extension map.
pub fn fetch_models_input(provider: &ProviderFile) -> Option<FetchModelsInput> {
    Some(ProviderTransport::from_file(provider)?.fetch_models_input(None))
}

/// Keep the provider's order and metadata without losing manual opt-ins on matching IDs.
pub(crate) fn merge_discovered_models(
    saved: &[ProviderModel],
    fetched: Result<FetchModelsResult, String>,
) -> Result<Vec<ProviderModel>, String> {
    let fetched = fetched?;
    let mut positions = HashMap::new();
    let mut merged: Vec<ProviderModel> = Vec::with_capacity(fetched.models.len());
    for model in fetched.models {
        let id = model.id.trim();
        if !id.is_empty()
            && let std::collections::hash_map::Entry::Vacant(slot) = positions.entry(id.to_owned())
        {
            slot.insert(merged.len());
            merged.push(model.into());
        }
    }

    // A manual entry does not prove discovery succeeded. Leave the saved catalog intact.
    if merged.is_empty() {
        return Err(if saved.is_empty() {
            ui_text!("settings.models.empty")
        } else {
            ui_text!("settings.providers.refresh.empty_unchanged")
        }
        .to_owned());
    }

    for model in saved {
        let Some(id) = model.id().map(str::trim).filter(|id| !id.is_empty()) else {
            continue;
        };
        if let Some(&index) = positions.get(id) {
            merged[index].keep_saved_metadata(model);
        } else if model.manual() {
            positions.insert(id.to_owned(), merged.len());
            merged.push(model.clone());
        }
    }
    Ok(merged)
}

/// Reclassify a provider's stored models without losing provider-advertised modalities.
pub fn classify_provider_models(
    provider: &ProviderFile,
) -> Vec<Option<Cow<'_, ProviderModalities>>> {
    let Some(kind) = provider.kind() else {
        return vec![None; provider.models.len()];
    };
    reconcile_saved_model_modalities(kind, &provider.base_url, &provider.models)
}

fn provider_models(provider: &ProviderFile) -> Vec<Model> {
    let Some(transport) = ProviderTransport::from_file(provider) else {
        return Vec::new();
    };
    let kind = transport.kind;
    if kind == ProviderKind::ManagedLocal {
        return Vec::new();
    }
    let modalities_list =
        reconcile_saved_model_modalities(kind, &provider.base_url, &provider.models);
    let enabled_ids: HashSet<&str> = provider.enabled_model_ids().collect();
    let disabled_ids: HashSet<&str> = provider.disabled_model_ids().collect();
    let translation_only_ids: HashSet<&str> = provider.translation_only_model_ids().collect();
    let default_modalities = ProviderModalities::default();
    let mut seen = HashSet::new();
    provider
        .models
        .iter()
        .zip(modalities_list)
        .filter_map(|(model, reclassified)| {
            let id = model.id()?.trim();
            if id.is_empty() || !seen.insert(id) {
                return None;
            }
            let modalities = reclassified
                .as_deref()
                .or_else(|| model.modalities())
                .unwrap_or(&default_modalities);
            let known_chat = modalities.known_chat();
            let unverified = modalities.unverified();
            let manual = model.manual();
            let enabled = if unverified && !manual {
                enabled_ids.contains(id)
            } else {
                !disabled_ids.contains(id)
            };
            if !enabled
                || !modalities.generation_supported()
                || modalities.lifecycle() == Some("retired")
                || (modalities.speech_synthesis() && !known_chat)
                || !(known_chat || unverified || manual)
            {
                return None;
            }
            let translation_only = model.translation_only()
                || translation_only_ids.contains(id)
                || (kind == ProviderKind::Ollama && is_plamo_ollama_model(id));
            let supports_image = !translation_only && modalities.supports_input("image");
            let supports_pdf =
                !translation_only && kind.spec().supports_pdf && modalities.supports_input("pdf");
            Some(Model {
                reference: format!("{}:{id}", provider.id),
                name: model.name().unwrap_or(id).to_owned(),
                provider_name: provider_display_name(provider).to_owned(),
                kind,
                raw_model_id: id.to_owned(),
                target: transport.clone().target(id.to_owned(), translation_only),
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
    let roles = settings.model_settings();
    [temporary, latest, roles.pin(mode.into()), roles.shared()]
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
    let pair = settings.mode_settings(mode).languages();
    (pair.source, pair.target)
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
                    let text = reply::history_text(reply)?.into_owned();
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
    let common = settings.common_settings();
    RunTurnInput {
        explanation_language: mumo_core::harness::types::ExplanationLanguage::from_locale(
            crate::i18n::current_locale_id(),
        ),
        current_mode: mode_id(current),
        auto_mode: common.auto_mode,
        approach: common.approach,
        detail: common.detail,
        glossary_enabled: settings.mode_settings(current).glossary(common.glossary),
        glossary_entries: settings.glossary_entries(),
        text,
        attachment: None,
        document_passage_retry: false,
        quiz_discussion_title: false,
        next_quiz_format: None,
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
    let values = settings.mode_settings(mode);
    let pair = values.languages();
    let (source, target) = (pair.source, pair.target);
    let style = values.style();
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
        preserve_tokens: Some(values.preserves_tokens()),
        show_notes: values.shows_notes(),
        show_examples: Some(values.shows_examples()),
        talk_variants: Some(values.talk_variants().into()),
        learn_kind: Some(values.learn_kind()),
        learn_level: Some(values.learn_level()),
        show_suggestion: Some(values.shows_suggestion()),
        reading_aid: Some(values.reading_aid()),
    }
}

/// The style instruction that the given mode would send, after local translation models override it.
pub fn style_instruction(
    settings: &SettingsFile,
    mode: Mode,
    model: Option<&Model>,
) -> Option<String> {
    let values = settings.mode_settings(mode);
    let style = values.style();
    let target = values.languages().target;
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
            .then(|| values.japanese_form().to_owned());
    }
    instruction.filter(|instruction| !instruction.trim().is_empty())
}

/// The model Snapshot uses: its own role, then the translate role, then the shared composer model.
pub fn snapshot_model<'a>(settings: &SettingsFile, models: &'a [Model]) -> Option<&'a Model> {
    let roles = settings.model_settings();
    [
        roles.pin(ModelRole::Snapshot),
        roles.pin(ModelRole::Translate),
        roles.shared(),
    ]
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
    let values = settings.mode_settings(Mode::Translate);
    let pair = values.languages();
    let (source, target) = (pair.source, pair.target);
    let source_language = find_language(source).filter(|_| source != AUTO_SOURCE);
    let target_language = find_language(target);
    let glossary = if values.glossary(settings.common_settings().glossary) {
        settings.glossary_entries()
    } else {
        Vec::new()
    };
    let snapshot = settings.snapshot_settings();
    SnapshotSyncConfig {
        enabled: snapshot.enabled,
        inpaint_enabled: snapshot.inpaint_enabled,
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
                kind: model.target.kind.id().to_owned(),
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
        capture_hotkey: snapshot.capture_hotkey.to_owned(),
        peek_hotkey: snapshot.peek_hotkey.to_owned(),
    }
}

#[cfg(test)]
mod tests;
