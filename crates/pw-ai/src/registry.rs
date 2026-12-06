//! Every AI provider Pitwall can talk to, and how each is reached.
//!
//! A **preset** describes a service (its API family, address, whether it needs a key, whether it
//! constrains answers to a JSON schema, whether it runs on this computer). A **provider** is one you
//! set up from a preset: an id of your choosing (also the keychain account for its key), optionally
//! another address, and whether it is on. You can set up several, and give each crew role its own
//! provider and model, so different models can check each other's work.
//!
//! No model is named here: models are listed from each provider at run time.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::claude::ClaudeProvider;
use crate::local::LocalProvider;
use crate::openai::{OpenAiConfig, OpenAiProvider};
use crate::provider::{AiError, Provider};

/// The API a preset speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Api {
    /// Claude's Messages API.
    Anthropic,
    /// OpenAI-compatible Chat Completions.
    OpenAi,
    /// Ollama's native API.
    Ollama,
}

/// A service Pitwall knows how to reach.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub api: Api,
    pub base: &'static str,
    pub needs_key: bool,
    /// Constrains answers to a JSON schema (otherwise the schema goes in the prompt).
    pub json_schema: bool,
    /// Runs on this computer: nothing leaves it.
    pub local: bool,
    pub max_tokens_field: &'static str,
    /// Where to get a key, or what to install.
    pub note: &'static str,
    /// Serves many vendors' models behind one key (OpenRouter and the like): every crew role can
    /// use a different vendor's model, and a reviewer can check work with another vendor's model.
    pub aggregator: bool,
}

const fn preset(
    id: &'static str,
    label: &'static str,
    api: Api,
    base: &'static str,
    json_schema: bool,
    note: &'static str,
) -> Preset {
    Preset {
        id,
        label,
        api,
        base,
        needs_key: true,
        json_schema,
        local: false,
        max_tokens_field: "max_tokens",
        note,
        aggregator: false,
    }
}

/// A service that serves many vendors' models through one OpenAI-compatible endpoint.
const fn aggregator(id: &'static str, label: &'static str, base: &'static str, note: &'static str) -> Preset {
    Preset {
        aggregator: true,
        ..preset(id, label, Api::OpenAi, base, false, note)
    }
}

pub const PRESETS: &[Preset] = &[
    preset(
        "anthropic",
        "Claude (Anthropic)",
        Api::Anthropic,
        "https://api.anthropic.com/",
        true,
        "A key from console.anthropic.com.",
    ),
    Preset {
        max_tokens_field: "max_completion_tokens",
        ..preset(
            "openai",
            "OpenAI",
            Api::OpenAi,
            "https://api.openai.com/v1/",
            true,
            "A key from platform.openai.com.",
        )
    },
    preset(
        "gemini",
        "Gemini (Google)",
        Api::OpenAi,
        "https://generativelanguage.googleapis.com/v1beta/openai/",
        true,
        "A key from Google AI Studio; uses Gemini's OpenAI-compatible endpoint.",
    ),
    preset(
        "deepseek",
        "DeepSeek",
        Api::OpenAi,
        "https://api.deepseek.com/v1/",
        false,
        "A key from platform.deepseek.com.",
    ),
    preset(
        "mistral",
        "Mistral",
        Api::OpenAi,
        "https://api.mistral.ai/v1/",
        true,
        "A key from console.mistral.ai.",
    ),
    preset(
        "groq",
        "Groq",
        Api::OpenAi,
        "https://api.groq.com/openai/v1/",
        false,
        "A key from console.groq.com.",
    ),
    preset(
        "xai",
        "Grok (xAI)",
        Api::OpenAi,
        "https://api.x.ai/v1/",
        true,
        "A key from console.x.ai.",
    ),
    aggregator(
        "openrouter",
        "OpenRouter",
        "https://openrouter.ai/api/v1/",
        "One key for many vendors' models, from openrouter.ai.",
    ),
    aggregator(
        "together",
        "Together AI",
        "https://api.together.xyz/v1/",
        "Open models from many labs; a key from api.together.ai.",
    ),
    aggregator(
        "fireworks",
        "Fireworks AI",
        "https://api.fireworks.ai/inference/v1/",
        "Open models from many labs; a key from fireworks.ai.",
    ),
    aggregator(
        "aimlapi",
        "AI/ML API",
        "https://api.aimlapi.com/v1/",
        "One key for many vendors' models, from aimlapi.com.",
    ),
    aggregator(
        "requesty",
        "Requesty",
        "https://router.requesty.ai/v1/",
        "One key for many vendors' models, from requesty.ai.",
    ),
    aggregator(
        "huggingface",
        "Hugging Face Inference Providers",
        "https://router.huggingface.co/v1/",
        "Models served by many inference providers; a token from huggingface.co.",
    ),
    aggregator(
        "nvidia",
        "NVIDIA NIM",
        "https://integrate.api.nvidia.com/v1/",
        "Many labs' models hosted by NVIDIA; a key from build.nvidia.com.",
    ),
    aggregator(
        "vercel",
        "Vercel AI Gateway",
        "https://ai-gateway.vercel.sh/v1/",
        "One key for many vendors' models, from vercel.com.",
    ),
    preset(
        "cerebras",
        "Cerebras",
        Api::OpenAi,
        "https://api.cerebras.ai/v1/",
        false,
        "A key from cloud.cerebras.ai.",
    ),
    Preset {
        needs_key: false,
        ..aggregator(
            "litellm",
            "LiteLLM proxy (yours)",
            "http://127.0.0.1:4000/v1/",
            "A LiteLLM proxy you run, routing to any providers you configured in it.",
        )
    },
    Preset {
        needs_key: false,
        local: true,
        ..preset(
            "ollama",
            "Ollama (this computer)",
            Api::Ollama,
            "http://127.0.0.1:11434/",
            true,
            "Install Ollama and pull a model; nothing leaves this computer.",
        )
    },
    Preset {
        needs_key: false,
        local: true,
        ..preset(
            "lmstudio",
            "LM Studio (this computer)",
            Api::OpenAi,
            "http://127.0.0.1:1234/v1/",
            true,
            "Start LM Studio's local server; nothing leaves this computer.",
        )
    },
    preset(
        "custom",
        "Other OpenAI-compatible service",
        Api::OpenAi,
        "",
        false,
        "Any service with an OpenAI-compatible API; enter its address.",
    ),
];

pub fn preset_by_id(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

/// A provider you set up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderConfig {
    /// Your name for it; also the keychain account its key is stored under.
    pub id: String,
    /// Which preset it is built from.
    pub preset: String,
    /// Another address than the preset's (a proxy, another port, a custom service).
    pub base_url: Option<String>,
    /// Override whether answers are constrained to a JSON schema.
    pub json_schema: Option<bool>,
    /// Override whether it runs on this computer. An address on this computer counts as local
    /// unless you say otherwise (say so for a local proxy that forwards to a cloud service).
    pub local: Option<bool>,
    pub enabled: bool,
    /// The model you chose for deep work (planning, critique, refinement) on this provider;
    /// `None` lets Pitwall pick the newest most capable it lists. Every role this provider serves
    /// uses it unless you chose a model for the role.
    pub deep_model: Option<String>,
    /// The model you chose for fast work (writing, summaries); `None` uses the deep one.
    pub fast_model: Option<String>,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            preset: "custom".into(),
            base_url: None,
            json_schema: None,
            local: None,
            enabled: true,
            deep_model: None,
            fast_model: None,
        }
    }
}

fn is_loopback(url: &str) -> bool {
    let host = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default();
    host == "localhost" || host == "127.0.0.1" || host == "::1" || host == "[::1]"
}

impl ProviderConfig {
    pub fn from_preset(p: &Preset) -> Self {
        Self {
            id: p.id.into(),
            preset: p.id.into(),
            ..Self::default()
        }
    }

    pub fn preset(&self) -> Option<&'static Preset> {
        preset_by_id(&self.preset)
    }

    /// The address used.
    pub fn base(&self) -> String {
        self.base_url
            .clone()
            .filter(|b| !b.trim().is_empty())
            .or_else(|| self.preset().map(|p| p.base.to_string()))
            .unwrap_or_default()
    }

    /// Runs on this computer (a local preset, or any address on the loopback interface).
    pub fn is_local(&self) -> bool {
        self.local
            .unwrap_or_else(|| self.preset().is_some_and(|p| p.local) || is_loopback(&self.base()))
    }

    pub fn needs_key(&self) -> bool {
        !self.is_local() && self.preset().is_none_or(|p| p.needs_key)
    }

    /// Problems that stop it being used; empty when it is fine.
    pub fn problems(&self) -> Vec<String> {
        let mut p = Vec::new();
        if self.id.trim().is_empty()
            || !self
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            p.push("the id is letters, digits, - and _".into());
        }
        if self.preset().is_none() {
            p.push(format!("unknown preset {}", self.preset));
        }
        if url::Url::parse(&self.base()).is_err() {
            p.push("the address is not a URL".into());
        }
        p
    }

    /// Builds the provider. `key` comes from the keychain (never from settings).
    pub fn connect(&self, key: Option<String>) -> Result<Arc<dyn Provider>, AiError> {
        let problems = self.problems();
        if !problems.is_empty() {
            return Err(AiError::BadRequest(problems.join("; ")));
        }
        let preset = self
            .preset()
            .ok_or_else(|| AiError::BadRequest("unknown preset".into()))?;
        let key = key.filter(|k| !k.trim().is_empty());
        if self.needs_key() && key.is_none() {
            return Err(AiError::NoKey);
        }
        Ok(match preset.api {
            Api::Anthropic => {
                let base = self.base();
                Arc::new(ClaudeProvider::with_base(key.unwrap_or_default(), &base)?)
            }
            Api::Ollama => Arc::new(LocalProvider::new(&self.base())?),
            Api::OpenAi => Arc::new(OpenAiProvider::new(OpenAiConfig {
                name: self.id.clone(),
                base: self.base(),
                key,
                json_schema: self.json_schema.unwrap_or(preset.json_schema),
                max_tokens_field: preset.max_tokens_field.into(),
                local: self.is_local(),
                gemini: preset.id == "gemini" || self.base().contains("generativelanguage.googleapis.com"),
            })?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_well_formed_and_providers_validate() {
        let ids: std::collections::HashSet<_> = PRESETS.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), PRESETS.len());
        for p in PRESETS.iter().filter(|p| p.id != "custom") {
            assert!(url::Url::parse(p.base).is_ok(), "{}", p.id);
            assert!(p.base.ends_with('/'), "{}", p.id);
        }
        let openai = ProviderConfig::from_preset(preset_by_id("openai").unwrap());
        assert!(openai.problems().is_empty());
        assert!(openai.needs_key() && !openai.is_local());
        assert!(matches!(openai.connect(None), Err(AiError::NoKey)));
        assert_eq!(openai.connect(Some("k".into())).unwrap().name(), "openai");

        let lm = ProviderConfig::from_preset(preset_by_id("lmstudio").unwrap());
        assert!(lm.is_local() && !lm.needs_key());
        assert!(lm.connect(None).unwrap().is_local());

        // A custom service on this computer counts as local and needs no key.
        let custom = ProviderConfig {
            id: "my-box".into(),
            base_url: Some("http://localhost:8080/v1/".into()),
            ..ProviderConfig::default()
        };
        assert!(custom.is_local() && custom.connect(None).is_ok());
        // A local proxy to a cloud service is marked as such, and then needs its key.
        let proxy = ProviderConfig {
            local: Some(false),
            ..custom.clone()
        };
        assert!(!proxy.is_local() && matches!(proxy.connect(None), Err(AiError::NoKey)));
        let bad = ProviderConfig {
            id: "has space".into(),
            ..ProviderConfig::default()
        };
        assert_eq!(bad.problems().len(), 2, "{:?}", bad.problems());
    }
}
