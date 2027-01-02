//! The provider trait and its errors.

use std::time::Duration;

use async_trait::async_trait;

use crate::types::{ChatRequest, ChatResponse, ModelInfo};

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AiError {
    #[error("no API key: add one in Settings → AI & crew")]
    NoKey,
    /// The key is wrong, revoked, or not allowed this service; the provider's own words.
    #[error("the provider rejected the API key{}", if .0.is_empty() { String::new() } else { format!(": {}", .0) })]
    Auth(String),
    #[error("the provider's rate limit was reached")]
    RateLimited { retry_after: Option<Duration> },
    #[error("the provider is unavailable: {0}")]
    Unavailable(String),
    #[error("the provider rejected the request: {0}")]
    BadRequest(String),
    #[error("network: {0}")]
    Network(String),
    #[error("the model declined{}", .category.as_ref().map(|c| format!(" ({c})")).unwrap_or_default())]
    Refused { category: Option<String> },
    #[error("the model reached its output limit before it finished, even after automatic retries")]
    Truncated,
    #[error("the answer did not pass validation: {0}")]
    Invalid(String),
    #[error("the run used its {0}-token allowance before returning a complete answer. Try a narrower request or check the AI Crew limits")]
    Budget(u64),
    #[error("not allowed: {0}")]
    NotAllowed(String),
    /// This model cannot be used with this key (not in its plan, a quota of zero, unknown to the
    /// service): retrying will not help, another model may.
    #[error("this model is not available with this key: {0}")]
    ModelUnavailable(String),
}

impl AiError {
    /// Worth retrying the same request later.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            AiError::RateLimited { .. } | AiError::Unavailable(_) | AiError::Network(_)
        )
    }

    /// Another model (of this provider or another) may answer where this one did not.
    pub fn tries_another_model(&self) -> bool {
        self.is_transient() || matches!(self, AiError::ModelUnavailable(_))
    }
}

/// An AI provider: Claude over HTTPS, or a local runtime.
#[async_trait]
pub trait Provider: Send + Sync {
    /// `"anthropic"` or `"local"`, for the transmission log.
    fn name(&self) -> &str;
    /// Nothing leaves the machine.
    fn is_local(&self) -> bool;
    /// The models available to this key or runtime, listed at run time.
    async fn models(&self) -> Result<Vec<ModelInfo>, AiError>;
    async fn chat(&self, request: &ChatRequest, model: &ModelInfo) -> Result<ChatResponse, AiError>;
    /// Whether this provider can search the web for this model ([`ChatRequest::web_search`]).
    fn web_search(&self, _model: &ModelInfo) -> bool {
        false
    }
}
