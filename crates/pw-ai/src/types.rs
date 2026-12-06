//! Provider-neutral conversation types.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How hard the model should think. Sent only when the model supports the level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Xhigh => "xhigh",
            Effort::Max => "max",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

/// One piece of a turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Part {
    Text {
        text: String,
    },
    ToolCall {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        id: String,
        content: String,
        is_error: bool,
    },
}

impl Part {
    pub fn text(t: impl Into<String>) -> Self {
        Part::Text { text: t.into() }
    }
}

/// A turn of the conversation. `raw` keeps a provider's own content for an assistant turn so it can
/// be sent back exactly as received (thinking blocks must not be edited).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub role: Role,
    pub parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<Value>,
}

impl Turn {
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            parts: vec![Part::text(text)],
            raw: None,
        }
    }
}

/// A tool the model may call. Schemas follow the strict subset: every object lists all its
/// properties as required and sets `additionalProperties: false`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    pub model: String,
    /// Frozen per role and prompt version, so the prefix caches.
    pub system: String,
    pub turns: Vec<Turn>,
    pub tools: Vec<ToolSpec>,
    /// JSON schema the final answer must follow (structured outputs where supported).
    pub output_schema: Option<Value>,
    pub max_tokens: u32,
    pub effort: Option<Effort>,
    /// Ask for adaptive thinking (only sent when the model supports it).
    pub thinking: bool,
    /// Let the model search the web, where its provider offers that (see
    /// [`crate::Provider::web_search`]). The answer is then not held to `output_schema` by the
    /// API (web search answers carry citations, which structured outputs do not allow).
    pub web_search: Option<WebSearch>,
}

/// Server-side web search: the provider runs the searches and the model cites what it found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebSearch {
    /// At most this many searches per request.
    pub max_uses: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    EndTurn,
    ToolUse,
    MaxTokens,
    Refusal { category: Option<String> },
    PauseTurn,
    Other(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// Web searches the provider ran (billed per search, on top of tokens).
    #[serde(default)]
    pub web_searches: u64,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.input_tokens + self.output_tokens + self.cache_read_tokens + self.cache_write_tokens
    }

    pub fn add(&mut self, other: &Usage) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cache_read_tokens += other.cache_read_tokens;
        self.cache_write_tokens += other.cache_write_tokens;
        self.web_searches += other.web_searches;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatResponse {
    pub parts: Vec<Part>,
    /// The provider's content as received, to send back unchanged.
    pub raw: Option<Value>,
    pub stop: Stop,
    pub usage: Usage,
    /// The model that answered (a server-side fallback can differ from the one asked).
    pub model: String,
}

impl ChatResponse {
    /// All text parts, joined.
    pub fn text(&self) -> String {
        self.parts
            .iter()
            .filter_map(|p| match p {
                Part::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("")
    }

    /// The turn to append to the conversation.
    pub fn turn(&self) -> Turn {
        Turn {
            role: Role::Assistant,
            parts: self.parts.clone(),
            raw: self.raw.clone(),
        }
    }
}

/// A model the provider offers, as listed at run time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub display_name: String,
    /// RFC 3339; newer sorts later.
    pub created_at: Option<String>,
    pub max_input_tokens: Option<u64>,
    pub max_tokens: Option<u64>,
    /// The provider's capability tree (Claude: `capabilities` from the Models API).
    #[serde(default)]
    pub capabilities: Value,
}

impl ModelInfo {
    /// `Some(true/false)` when the capability tree says, `None` when it is silent.
    pub fn supports(&self, path: &[&str]) -> Option<bool> {
        let mut node = &self.capabilities;
        for key in path {
            node = node.get(key)?;
        }
        node.get("supported").and_then(Value::as_bool)
    }

    pub fn structured_outputs(&self) -> bool {
        self.supports(&["structured_outputs"]).unwrap_or(false)
    }

    pub fn adaptive_thinking(&self) -> bool {
        self.supports(&["thinking", "types", "adaptive"]).unwrap_or(false)
    }

    pub fn effort(&self, e: Effort) -> bool {
        self.supports(&["effort", e.as_str()]).unwrap_or(false)
    }

    /// The output-token cap to actually send: never more than the model advertises, so a free-tier
    /// key is not rejected for asking beyond the model's own limit (a common cause of "no output").
    /// A small floor keeps a tiny-limit model from being clamped to uselessness; when the limit is
    /// unknown the request is sent as asked.
    pub fn cap_output(&self, requested: u32) -> u32 {
        match self.max_tokens {
            Some(limit) => requested.min((limit as u32).max(256)),
            None => requested,
        }
    }
}
