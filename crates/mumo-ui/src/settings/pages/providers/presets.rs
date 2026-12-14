use super::*;

#[derive(Clone, Copy)]
pub(crate) struct ProviderPreset {
    pub(crate) preset_id: &'static str,
    pub(crate) name: fn() -> &'static str,
    pub(crate) kind: ProviderKind,
    pub(crate) default_url: &'static str,
    pub(crate) default_auth_mode: AuthMode,
    pub(crate) description: fn() -> &'static str,
    pub(crate) is_gateway: bool,
}

impl ProviderPreset {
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
        if preset_id == "gateway" {
            return Ok(format!("gateway-{}", &Uuid::new_v4().to_string()[..8]));
        }
        let ids = store.list_ids().map_err(|err| {
            ui_fmt!(
                "settings.providers.save_provider_editor.save_error",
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
    file.extra
        .get("presetId")
        .and_then(Value::as_str)
        .unwrap_or(&file.id)
        == preset_id
}

/// Primary 3 connection options displayed as equal-sized cards in both Onboarding and Settings.
pub(crate) const PRIMARY_PRESETS: [ProviderPreset; 3] = [
    ProviderPreset {
        preset_id: "gemini",
        name: || "Gemini",
        kind: ProviderKind::Gemini,
        default_url: "https://generativelanguage.googleapis.com/v1beta",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.gemini_desc"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "chatgpt-oauth",
        name: || ui_text!("settings.providers.chatgpt_subscription"),
        kind: ProviderKind::Openai,
        default_url: OPENAI_OFFICIAL_BASE_URL,
        default_auth_mode: AuthMode::OAuth,
        description: || ui_text!("settings.providers.chatgpt_oauth_desc"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "mumo-local",
        name: || ui_text!("settings.providers.local_llm"),
        kind: ProviderKind::ManagedLocal,
        default_url: "",
        default_auth_mode: AuthMode::None,
        description: || ui_text!("settings.providers.local_llm_desc"),
        is_gateway: false,
    },
];

/// Additional connection methods placed under the compact "Other connection options" disclosure.
pub(crate) const OTHER_PRESETS: [ProviderPreset; 7] = [
    ProviderPreset {
        preset_id: "anthropic",
        name: || "Anthropic",
        kind: ProviderKind::Anthropic,
        default_url: "https://api.anthropic.com",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.api"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "groq",
        name: || "Groq",
        kind: ProviderKind::Groq,
        default_url: "https://api.groq.com/openai/v1",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.api_2"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "lmstudio",
        name: || "LM Studio",
        kind: ProviderKind::OpenaiCompat,
        default_url: "http://localhost:1234/v1",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.lm_studio_server"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "ollama",
        name: || "Ollama",
        kind: ProviderKind::Ollama,
        default_url: "http://localhost:11434",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.ollama_server"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "openai",
        name: || "OpenAI",
        kind: ProviderKind::Openai,
        default_url: OPENAI_OFFICIAL_BASE_URL,
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.openai_api"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "xai",
        name: || "xAI",
        kind: ProviderKind::Xai,
        default_url: "https://api.x.ai/v1",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.api_3"),
        is_gateway: false,
    },
    ProviderPreset {
        preset_id: "gateway",
        name: || ui_text!("settings.providers.custom"),
        kind: ProviderKind::OpenaiCompat,
        default_url: "",
        default_auth_mode: AuthMode::Default,
        description: || ui_text!("settings.providers.openai"),
        is_gateway: true,
    },
];

/// Official API key issuance link and concise step-by-step instructions shared by Onboarding and Settings.
#[derive(Clone, Copy)]
pub(crate) struct ApiKeyGuide {
    pub(crate) url: &'static str,
    pub(crate) create_label: fn() -> &'static str,
    pub(crate) service_name: &'static str,
    pub(crate) is_gemini: bool,
}

pub(crate) fn api_key_guide(kind: ProviderKind, preset_id: &str) -> Option<ApiKeyGuide> {
    if preset_id == "gateway" || preset_id == "chatgpt-oauth" || preset_id == "lmstudio" {
        return None;
    }
    match kind {
        ProviderKind::Gemini => Some(ApiKeyGuide {
            url: "https://aistudio.google.com/apikey",
            create_label: || ui_text!("settings.providers.api_key_guide.create_gemini"),
            service_name: "Google AI Studio",
            is_gemini: true,
        }),
        ProviderKind::Openai => Some(ApiKeyGuide {
            url: "https://platform.openai.com/api-keys",
            create_label: || ui_text!("settings.providers.api_key_guide.create_openai"),
            service_name: "OpenAI Platform",
            is_gemini: false,
        }),
        ProviderKind::Anthropic => Some(ApiKeyGuide {
            url: "https://platform.claude.com/keys/api-keys",
            create_label: || ui_text!("settings.providers.api_key_guide.create_anthropic"),
            service_name: "Anthropic Console",
            is_gemini: false,
        }),
        ProviderKind::Groq => Some(ApiKeyGuide {
            url: "https://console.groq.com/keys",
            create_label: || ui_text!("settings.providers.api_key_guide.create_groq"),
            service_name: "Groq Console",
            is_gemini: false,
        }),
        ProviderKind::Xai => Some(ApiKeyGuide {
            url: "https://console.x.ai/team/default/api-keys",
            create_label: || ui_text!("settings.providers.api_key_guide.create_xai"),
            service_name: "xAI Console",
            is_gemini: false,
        }),
        _ => None,
    }
}

pub(super) fn saved_is_gateway(id: &str, kind: ProviderKind) -> bool {
    PRIMARY_PRESETS
        .into_iter()
        .chain(OTHER_PRESETS)
        .find(|preset| preset.preset_id == id)
        .map_or_else(
            || {
                matches!(
                    kind,
                    ProviderKind::OpenaiCompat | ProviderKind::AnthropicCompat
                )
            },
            |preset| preset.is_gateway,
        )
}
