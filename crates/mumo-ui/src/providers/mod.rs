//! Provider setup shared by settings and onboarding.
mod auth_ui;
mod connection;
pub(crate) mod presets;

pub(crate) use auth_ui::{
    oauth_status_card, render_api_key_guide, render_chatgpt_sign_in_button,
    render_chatgpt_usage_banner, render_chatgpt_welcome,
};
pub(crate) use presets::{
    OTHER_PRESETS, PRIMARY_PRESETS, ProviderPreset, api_key_guide, key_placeholder,
};

pub(crate) use connection::{
    ConnectionFieldError, Draft, SetupMode, format_byok_error, mark_chatgpt_welcome, option_values,
    refresh_models, register_provider_id, save_edit, sign_in,
};
