mod view;

use gpui_kit::{App, AppContext as _, Context, Entity, Window, base::input::InputState};
use mumo_core::byok::types::{AuthMode, NameValuePair, ProviderKind};

type AuthOption = (AuthMode, &'static str, fn() -> &'static str);
type GatewayKindOption = (ProviderKind, fn() -> &'static str);

const AUTH_OPTIONS: [AuthOption; 7] = [
    (AuthMode::Default, "default", || {
        ui_text!("settings.providers.labels.label")
    }),
    (AuthMode::OAuth, "oauth", || {
        ui_text!("settings.providers.oauth_label")
    }),
    (AuthMode::Bearer, "bearer", || {
        ui_text!("settings.providers.labels.label_2")
    }),
    (AuthMode::XApiKey, "x_api_key", || {
        ui_text!("settings.providers.header")
    }),
    (AuthMode::ApiKey, "api_key", || {
        ui_text!("settings.providers.header_2")
    }),
    (AuthMode::CustomHeader, "custom_header", || {
        ui_text!("settings.providers.provider_editor_subpage.custom_header")
    }),
    (AuthMode::None, "none", || {
        ui_text!("settings.providers.auth")
    }),
];

pub(crate) const GATEWAY_KINDS: [GatewayKindOption; 4] = [
    (ProviderKind::OpenaiCompat, || {
        ui_text!("settings.providers.openai_2")
    }),
    (ProviderKind::AnthropicCompat, || {
        ui_text!("settings.providers.labels.label_3")
    }),
    (ProviderKind::Gemini, || "Gemini"),
    (ProviderKind::Ollama, || "Ollama"),
];

fn auth_mode_key(mode: AuthMode) -> &'static str {
    AUTH_OPTIONS
        .iter()
        .find(|(m, _, _)| *m == mode)
        .map_or("default", |(_, key, _)| *key)
}

pub(crate) fn requires_api_key(kind: ProviderKind, auth: AuthMode) -> bool {
    match auth {
        AuthMode::None | AuthMode::OAuth => false,
        AuthMode::Default => !matches!(
            kind,
            ProviderKind::Ollama | ProviderKind::OpenaiCompat | ProviderKind::ManagedLocal
        ),
        _ => true,
    }
}

struct PairInputRow {
    name: Entity<InputState>,
    value: Entity<InputState>,
}

pub(crate) struct ProviderOptions {
    pub auth_mode: AuthMode,
    auth_header_name: Entity<InputState>,
    auth_header_prefix: Entity<InputState>,
    custom_headers: Vec<PairInputRow>,
    query_params: Vec<PairInputRow>,
}

#[derive(Default)]
pub(crate) struct ProviderValues {
    pub auth_header_name: Option<String>,
    pub auth_header_prefix: Option<String>,
    pub custom_headers: Vec<NameValuePair>,
    pub query_params: Vec<NameValuePair>,
}

fn input<V: 'static>(
    placeholder: &'static str,
    value: String,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    })
}

impl PairInputRow {
    fn new<V: 'static>(
        is_query: bool,
        name: String,
        value: String,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let placeholder = if is_query {
            ui_text!("settings.providers.kv_editor_block.key")
        } else {
            ui_text!("settings.providers.open_provider_editor.header")
        };
        Self {
            name: input(placeholder, name, window, cx),
            value: input(
                ui_text!("settings.providers.open_provider_editor.placeholder_2"),
                value,
                window,
                cx,
            ),
        }
    }
}
impl ProviderOptions {
    pub(crate) fn new<V: 'static>(
        auth_mode: AuthMode,
        values: ProviderValues,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let mut rows = |items: Vec<NameValuePair>, is_query| {
            items
                .into_iter()
                .map(|item| PairInputRow::new(is_query, item.name, item.value, window, cx))
                .collect()
        };
        Self {
            auth_mode,
            custom_headers: rows(values.custom_headers, false),
            query_params: rows(values.query_params, true),
            auth_header_name: input(
                "X-API-Key",
                values.auth_header_name.unwrap_or_default(),
                window,
                cx,
            ),
            auth_header_prefix: input(
                ui_text!("settings.providers.open_provider_editor.placeholder"),
                values.auth_header_prefix.unwrap_or_default(),
                window,
                cx,
            ),
        }
    }

    pub(crate) fn values(&self, cx: &App) -> ProviderValues {
        let optional = |field: &Entity<InputState>| {
            let value = field.read(cx).value().trim().to_owned();
            (!value.is_empty()).then_some(value)
        };
        ProviderValues {
            auth_header_name: optional(&self.auth_header_name),
            auth_header_prefix: optional(&self.auth_header_prefix),
            custom_headers: collect_pairs(&self.custom_headers, cx),
            query_params: collect_pairs(&self.query_params, cx),
        }
    }

    pub(crate) fn set_disabled(&self, disabled: bool, cx: &mut App) {
        let rows = self.custom_headers.iter().chain(&self.query_params);
        for field in [&self.auth_header_name, &self.auth_header_prefix]
            .into_iter()
            .chain(rows.flat_map(|row| [&row.name, &row.value]))
        {
            field.update(cx, |state, cx| state.set_disabled(disabled, cx));
        }
    }

    pub(crate) fn is_chatgpt_oauth(&self, is_gateway: bool) -> bool {
        self.auth_mode == AuthMode::OAuth && !is_gateway
    }
    pub(crate) fn shows_key(&self, saved: bool) -> bool {
        self.auth_mode != AuthMode::None || saved
    }
    fn rows_mut(&mut self, is_query: bool) -> &mut Vec<PairInputRow> {
        if is_query {
            &mut self.query_params
        } else {
            &mut self.custom_headers
        }
    }
}

fn collect_pairs(rows: &[PairInputRow], cx: &App) -> Vec<NameValuePair> {
    rows.iter()
        .filter_map(|row| {
            let name = row.name.read(cx).value().trim().to_owned();
            if name.is_empty() {
                return None;
            }
            Some(NameValuePair {
                name,
                value: row.value.read(cx).value().trim().to_owned(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_requirements_follow_the_auth_scheme() {
        for kind in [
            ProviderKind::Gemini,
            ProviderKind::OpenaiCompat,
            ProviderKind::Ollama,
        ] {
            assert!(!requires_api_key(kind, AuthMode::None));
            assert!(!requires_api_key(kind, AuthMode::OAuth));
            assert!(requires_api_key(kind, AuthMode::CustomHeader));
        }
        assert!(requires_api_key(ProviderKind::Gemini, AuthMode::Default));
        assert!(!requires_api_key(ProviderKind::Ollama, AuthMode::Default));
        assert!(!requires_api_key(
            ProviderKind::OpenaiCompat,
            AuthMode::Default
        ));
    }
}
