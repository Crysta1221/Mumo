use serde::{Deserialize, Serialize};

use super::{REQUIRED_USAGE_SCOPE, now_epoch_secs};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthCredentialRecord {
    pub issuer: String,
    pub subject: String,
    pub email: Option<String>,
    pub client_id: String,
    pub ext_agent_host_id: String,
    pub id_token: Option<String>,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub expires_at_epoch_secs: u64,
    pub scopes: Vec<String>,
}

/// Custom `Debug` omits all token values so secrets can never leak into logs or panic messages.
impl std::fmt::Debug for OAuthCredentialRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthCredentialRecord")
            .field("issuer", &self.issuer)
            .field("subject", &self.subject)
            .field("email", &self.email)
            .field("client_id", &self.client_id)
            .field("ext_agent_host_id", &self.ext_agent_host_id)
            .field("has_id_token", &self.id_token.is_some())
            .field("has_access_token", &self.access_token.is_some())
            .field("has_refresh_token", &self.refresh_token.is_some())
            .field("expires_at_epoch_secs", &self.expires_at_epoch_secs)
            .field("scopes", &self.scopes)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuthConnectionState {
    NotConnected,
    Connected,
    NeedsReauth,
    PlanUsageDisabled,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OAuthStatus {
    pub connected: bool,
    pub email: Option<String>,
    pub subject: Option<String>,
    pub needs_reauth: bool,
    pub plan_usage_enabled: bool,
}

impl OAuthStatus {
    pub fn state(&self) -> OAuthConnectionState {
        if self.connected {
            OAuthConnectionState::Connected
        } else if self.needs_reauth {
            OAuthConnectionState::NeedsReauth
        } else if self.subject.is_some() && !self.plan_usage_enabled {
            OAuthConnectionState::PlanUsageDisabled
        } else {
            OAuthConnectionState::NotConnected
        }
    }
}

impl OAuthCredentialRecord {
    pub fn has_usage_scope(&self) -> bool {
        self.scopes
            .iter()
            .any(|scope| scope == REQUIRED_USAGE_SCOPE)
    }

    fn has_refresh_token(&self) -> bool {
        self.refresh_token
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty())
    }

    fn has_non_expired_access_token(&self, now: u64) -> bool {
        self.access_token
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty())
            && (self.expires_at_epoch_secs == 0 || now < self.expires_at_epoch_secs)
    }

    fn has_usable_tokens_at(&self, now: u64) -> bool {
        self.has_refresh_token() || self.has_non_expired_access_token(now)
    }

    fn is_connected_at(&self, now: u64) -> bool {
        self.has_usable_tokens_at(now) && self.has_usage_scope()
    }

    pub fn needs_reauth(&self) -> bool {
        self.needs_reauth_at(now_epoch_secs())
    }

    fn needs_reauth_at(&self, now: u64) -> bool {
        !self.client_id.trim().is_empty() && !self.has_usable_tokens_at(now)
    }

    pub fn to_status(&self) -> OAuthStatus {
        self.to_status_at(now_epoch_secs())
    }

    pub(super) fn to_status_at(&self, now: u64) -> OAuthStatus {
        let plan_usage_enabled = self.has_usage_scope();
        OAuthStatus {
            connected: self.is_connected_at(now),
            email: self.email.clone(),
            subject: (!self.subject.is_empty()).then(|| self.subject.clone()),
            needs_reauth: self.needs_reauth_at(now),
            plan_usage_enabled,
        }
    }
}
