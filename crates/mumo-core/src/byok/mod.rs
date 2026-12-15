//! Bring-your-own-key providers: stored API keys, model discovery and completions.

pub(crate) mod http;
mod providers;
mod stream;
mod transport;
pub mod types;

pub mod completion;
pub mod keys;
pub mod managed_local;
pub mod oauth;
pub(crate) mod ollama_template;
pub use ollama_template::is_plamo_ollama_model;
pub mod models;

pub(crate) use completion::{PreparedTarget, build_completion_client, prepare_target};
pub use managed_local::PROVIDER_ID as MANAGED_LOCAL_PROVIDER_ID;
pub use providers::ProviderSpec;
pub use stream::AttachmentInput;
pub use types::ProviderTarget;
pub(crate) use types::{CompleteResult, EMPTY_RESPONSE};

pub(crate) use crate::paths::APP_IDENTIFIER as KEYRING_SERVICE;
