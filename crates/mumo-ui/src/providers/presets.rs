use mumo_core::{
    byok::types::{AuthMode, ProviderKind},
    storage::{ProviderFile, ProviderStore},
};
use uuid::Uuid;

#[derive(Clone, Copy)]
enum Tier {
    Primary,
    Other,
}

#[derive(Clone, Copy)]
pub(crate) enum ProviderLogo {
    Color(&'static str),
    Mono(&'static str),
    Local,
    Server,
    Gateway,
}

#[derive(Clone, Copy)]
pub(crate) struct ProviderPreset {
    pub(crate) preset_id: &'static str,
    pub(crate) name: fn() -> &'static str,
    pub(crate) kind: ProviderKind,
    pub(crate) default_url: &'static str,
    pub(crate) default_auth_mode: AuthMode,
    pub(crate) description: fn() -> &'static str,
    pub(crate) is_gateway: bool,
    pub(crate) is_local_server: bool,
    tier: Tier,
    pub(crate) logo: ProviderLogo,
    pub(crate) search_keywords: &'static [&'static str],
    key_placeholder: fn() -> &'static str,
    api_key_guide: Option<ApiKeyGuide>,
}

impl ProviderPreset {
    pub(crate) fn by_id(id: &str) -> Option<ProviderPreset> {
        preset_by_id(id)
    }

    pub(crate) fn existing(self, saved: &[ProviderFile]) -> Option<&ProviderFile> {
        if self.is_gateway || self.kind == ProviderKind::ManagedLocal {
            return None;
        }
        saved
            .iter()
            .find(|file| matches_preset(file, self.preset_id))
    }

    /// Check again at submission in case the chooser was opened before another save.
    pub(crate) fn resolve_id(
        store: &ProviderStore,
        preset_id: &str,
        editing_id: Option<String>,
    ) -> Result<String, String> {
        if let Some(id) = editing_id {
            return Ok(id);
        }
        if Self::by_id(preset_id).is_some_and(|preset| preset.is_gateway) {
            return Ok(format!("{preset_id}-{}", &Uuid::new_v4().to_string()[..8]));
        }
        let ids = store.list_ids().map_err(|err| {
            ui_fmt!(
                "settings.providers.validation.save_error",
                err = err
            )
        })?;
        if ids.iter().any(|id| {
            id == preset_id
                || store
                    .load(id)
                    .is_ok_and(|file| matches_preset(&file, preset_id))
        }) {
            return Err(ui_text!("settings.providers.preset_choices.duplicate").into());
        }
        Ok(preset_id.to_owned())
    }
}

fn matches_preset(file: &ProviderFile, preset_id: &str) -> bool {
    file.preset_id().unwrap_or(&file.id) == preset_id
}

/// Primary cards come first; both screens and search read this single catalog.
pub(crate) const PRESETS: &[ProviderPreset] = &[
    ProviderPreset {
        preset_id: "gemini",
        name: || "Gemini",
        kind: ProviderKind::Gemini,
        default_url: ProviderKind::Gemini.spec().default_base_url,
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.gemini_desc"),
        is_gateway: false,
        is_local_server: false,
        tier: Tier::Primary,
        logo: ProviderLogo::Color("gemini-color"),
        search_keywords: &[
            "gemini",
            "google",
            "ai studio",
            "api key",
            "apiキー",
            "接続先",
            "プロバイダー",
        ],
        key_placeholder: || "AIza...",
        api_key_guide: Some(ApiKeyGuide {
            url: "https://aistudio.google.com/apikey",
            create_label: || ui_text!("settings.providers.api_key_guide.create_gemini"),
            service_name: "Google AI Studio",
            is_gemini: true,
        }),
    },
    ProviderPreset {
        preset_id: "chatgpt-oauth",
        name: || ui_text!("settings.providers.chatgpt_subscription"),
        kind: ProviderKind::Openai,
        default_url: ProviderKind::Openai.spec().default_base_url,
        default_auth_mode: AuthMode::OAuth,
        description: || ui_text!("settings.providers.chatgpt_oauth_desc"),
        is_gateway: false,
        is_local_server: false,
        tier: Tier::Primary,
        logo: ProviderLogo::Mono("logos/openai.svg"),
        search_keywords: &[
            "chatgpt",
            "openai",
            "oauth",
            "サインイン",
            "ログイン",
            "gpt",
            "接続先",
            "プロバイダー",
        ],
        key_placeholder: || "sk-...",
        api_key_guide: None,
    },
    ProviderPreset {
        preset_id: mumo_core::byok::MANAGED_LOCAL_PROVIDER_ID,
        name: || ui_text!("settings.providers.local_llm"),
        kind: ProviderKind::ManagedLocal,
        default_url: ProviderKind::ManagedLocal.spec().default_base_url,
        default_auth_mode: AuthMode::None,
        description: || ui_text!("settings.providers.local_llm_desc"),
        is_gateway: false,
        is_local_server: false,
        tier: Tier::Primary,
        logo: ProviderLogo::Local,
        search_keywords: &[
            "plamo",
            "plamo 3",
            "量子化",
            "quantization",
            "q4_k_m",
            "gguf",
            "hugging face",
            "ローカル",
            "ローカルモデル",
            "ローカルllm",
            "このpcで翻訳",
            "オフライン",
            "llama",
            "qwen",
            "hy-mt",
        ],
        key_placeholder: || "sk-...",
        api_key_guide: None,
    },
    ProviderPreset {
        preset_id: "anthropic",
        name: || "Anthropic",
        kind: ProviderKind::Anthropic,
        default_url: ProviderKind::Anthropic.spec().default_base_url,
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.presets.anthropic_desc"),
        is_gateway: false,
        is_local_server: false,
        tier: Tier::Other,
        logo: ProviderLogo::Color("claude-color"),
        search_keywords: &["anthropic", "claude", "api key", "apiキー", "接続先"],
        key_placeholder: || "sk-ant-...",
        api_key_guide: Some(ApiKeyGuide {
            url: "https://platform.claude.com/keys/api-keys",
            create_label: || ui_text!("settings.providers.api_key_guide.create_anthropic"),
            service_name: "Anthropic Console",
            is_gemini: false,
        }),
    },
    ProviderPreset {
        preset_id: "groq",
        name: || "Groq",
        kind: ProviderKind::Groq,
        default_url: ProviderKind::Groq.spec().default_base_url,
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.presets.groq_desc"),
        is_gateway: false,
        is_local_server: false,
        tier: Tier::Other,
        logo: ProviderLogo::Mono("logos/groq.svg"),
        search_keywords: &["groq", "api key", "apiキー"],
        key_placeholder: || "gsk_...",
        api_key_guide: Some(ApiKeyGuide {
            url: "https://console.groq.com/keys",
            create_label: || ui_text!("settings.providers.api_key_guide.create_groq"),
            service_name: "Groq Console",
            is_gemini: false,
        }),
    },
    ProviderPreset {
        preset_id: "lmstudio",
        name: || "LM Studio",
        kind: ProviderKind::OpenaiCompat,
        default_url: "http://localhost:1234/v1",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.lm_studio_server"),
        is_gateway: false,
        is_local_server: true,
        tier: Tier::Other,
        logo: ProviderLogo::Server,
        search_keywords: &["lm studio", "lmstudio", "ローカル", "localhost", "接続先"],
        key_placeholder: || ui_text!("settings.providers.fields.optional_key_placeholder"),
        api_key_guide: None,
    },
    ProviderPreset {
        preset_id: "ollama",
        name: || "Ollama",
        kind: ProviderKind::Ollama,
        default_url: ProviderKind::Ollama.spec().default_base_url,
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.ollama_server"),
        is_gateway: false,
        is_local_server: true,
        tier: Tier::Other,
        logo: ProviderLogo::Mono("logos/ollama.svg"),
        search_keywords: &["ollama", "ローカル", "localhost", "接続先"],
        key_placeholder: || ui_text!("settings.providers.fields.optional_key_placeholder"),
        api_key_guide: None,
    },
    ProviderPreset {
        preset_id: "openai",
        name: || "OpenAI",
        kind: ProviderKind::Openai,
        default_url: ProviderKind::Openai.spec().default_base_url,
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.openai_api"),
        is_gateway: false,
        is_local_server: false,
        tier: Tier::Other,
        logo: ProviderLogo::Mono("logos/openai.svg"),
        search_keywords: &["openai", "api key", "apiキー"],
        key_placeholder: || "sk-...",
        api_key_guide: Some(ApiKeyGuide {
            url: "https://platform.openai.com/api-keys",
            create_label: || ui_text!("settings.providers.api_key_guide.create_openai"),
            service_name: "OpenAI Platform",
            is_gemini: false,
        }),
    },
    ProviderPreset {
        preset_id: "xai",
        name: || "xAI",
        kind: ProviderKind::Xai,
        default_url: ProviderKind::Xai.spec().default_base_url,
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.presets.xai_desc"),
        is_gateway: false,
        is_local_server: false,
        tier: Tier::Other,
        logo: ProviderLogo::Mono("logos/xai.svg"),
        search_keywords: &["xai", "grok", "api key", "apiキー"],
        key_placeholder: || "xai-...",
        api_key_guide: Some(ApiKeyGuide {
            url: "https://console.x.ai/team/default/api-keys",
            create_label: || ui_text!("settings.providers.api_key_guide.create_xai"),
            service_name: "xAI Console",
            is_gemini: false,
        }),
    },
    ProviderPreset {
        preset_id: "gateway",
        name: || ui_text!("settings.providers.custom"),
        kind: ProviderKind::OpenaiCompat,
        default_url: ProviderKind::OpenaiCompat.spec().default_base_url,
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.openai"),
        is_gateway: true,
        is_local_server: false,
        tier: Tier::Other,
        logo: ProviderLogo::Gateway,
        search_keywords: &[
            "カスタム",
            "gateway",
            "openai互換",
            "base url",
            "ヘッダー",
            "ほかの接続方法",
        ],
        key_placeholder: || ui_text!("settings.providers.fields.optional_key_placeholder"),
        api_key_guide: None,
    },
];

const GROUPS: (&[ProviderPreset], &[ProviderPreset]) = {
    let mut split = 0;
    while split < PRESETS.len() && matches!(PRESETS[split].tier, Tier::Primary) {
        split += 1;
    }
    let mut next = split;
    while next < PRESETS.len() {
        assert!(
            matches!(PRESETS[next].tier, Tier::Other),
            "primary presets must be first"
        );
        next += 1;
    }
    PRESETS.split_at(split)
};

pub(crate) const PRIMARY_PRESETS: &[ProviderPreset] = GROUPS.0;
pub(crate) const OTHER_PRESETS: &[ProviderPreset] = GROUPS.1;

fn preset_by_id(id: &str) -> Option<ProviderPreset> {
    PRESETS
        .iter()
        .copied()
        .find(|preset| preset.preset_id == id)
}

fn default_preset(kind: ProviderKind) -> Option<ProviderPreset> {
    PRESETS.iter().copied().find(|preset| {
        preset.kind == kind
            && preset.default_auth_mode != AuthMode::OAuth
            && (!preset.is_local_server || kind.spec().is_local)
    })
}

pub(crate) fn logo(id: &str, kind: ProviderKind) -> ProviderLogo {
    if kind == ProviderKind::ManagedLocal {
        return ProviderLogo::Local;
    }
    preset_by_id(id)
        .or_else(|| default_preset(kind))
        .map_or(ProviderLogo::Gateway, |preset| preset.logo)
}

pub(crate) fn key_placeholder(kind: ProviderKind) -> &'static str {
    default_preset(kind).map_or("sk-...", |preset| (preset.key_placeholder)())
}

/// Official API key issuance link and concise step-by-step instructions shared by Onboarding and Settings.
#[derive(Clone, Copy)]
pub(crate) struct ApiKeyGuide {
    pub(crate) url: &'static str,
    pub(crate) create_label: fn() -> &'static str,
    pub(crate) service_name: &'static str,
    pub(crate) is_gemini: bool,
}

pub(crate) fn api_key_guide(kind: ProviderKind, preset_id: &str) -> Option<ApiKeyGuide> {
    let preset = preset_by_id(preset_id).or_else(|| default_preset(kind))?;
    if preset.kind != kind {
        return None;
    }
    preset.api_key_guide
}

pub(crate) fn saved_is_gateway(id: &str, kind: ProviderKind) -> bool {
    preset_by_id(id).map_or_else(
        || {
            matches!(
                kind,
                ProviderKind::OpenaiCompat | ProviderKind::AnthropicCompat
            )
        },
        |preset| preset.is_gateway,
    )
}
