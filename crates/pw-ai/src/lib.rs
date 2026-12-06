//! # pw-ai: AI behind one trait
//!
//! Providers ([`Provider`]): Claude over raw HTTPS ([`ClaudeProvider`], there is no official Rust
//! SDK), any OpenAI-compatible service ([`OpenAiProvider`]: OpenAI, Gemini, DeepSeek, Mistral, Groq,
//! xAI, OpenRouter, Together, LM Studio, custom) and Ollama ([`LocalProvider`]); [`registry`] lists
//! the presets and builds a provider from your settings. Models are listed at run time; no model ID is
//! written in code or config ([`models::pick`]). Keys live in the OS keychain and are handed in by
//! the caller. [`agent::run`] runs one role with a frozen prompt, allowed tools, a JSON answer schema
//! and a token budget, and validates everything it gets back. See `docs/AI.md` and ADR-0009/0016.

pub mod agent;
pub mod claude;
pub mod listing;
pub mod local;
pub mod models;
pub mod openai;
pub mod pace;
pub mod privacy;
pub mod probe;
pub mod provider;
pub mod registry;
pub mod schema;
pub mod types;

/// An HTTP client builder that, besides the built-in roots, trusts the certificates in the file
/// `SSL_CERT_FILE` names, the standard place a corporate network that inspects TLS (or a sandbox)
/// puts its certificate authority. Verification stays on; an unreadable file adds nothing.
pub fn http_client() -> reqwest::ClientBuilder {
    let mut b = reqwest::Client::builder();
    if let Some(path) = std::env::var_os("SSL_CERT_FILE")
        && let Ok(pem) = std::fs::read(&path)
        && let Ok(certs) = reqwest::Certificate::from_pem_bundle(&pem)
    {
        for c in certs {
            b = b.add_root_certificate(c);
        }
    }
    b
}

pub use agent::{AgentRun, AgentSpec, CallRecord, NoLog, NoTools, ToolHost, UsageSink};
pub use claude::ClaudeProvider;
pub use local::LocalProvider;
pub use models::Tier;
pub use openai::{OpenAiConfig, OpenAiProvider};
pub use privacy::{Exposure, PrivacyMode};
pub use probe::{Probe, probe};
pub use provider::{AiError, Provider};
pub use registry::{PRESETS, Preset, ProviderConfig};
pub use types::WebSearch;
pub use types::{ChatRequest, ChatResponse, Effort, ModelInfo, Part, Role, Stop, ToolSpec, Turn, Usage};

/// Keychain service for provider keys; the account is the provider's id (`"anthropic"`, `"openai"`,
/// or the id you gave it).
pub const KEYCHAIN_SERVICE: &str = "pitwall.ai";
