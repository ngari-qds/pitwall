//! Claude over raw HTTPS (there is no official Rust SDK): the Messages API with tool use and
//! structured outputs, and the Models API so no model ID is ever written into code or config.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Map, Value, json};
use url::Url;

use crate::provider::{AiError, Provider};
use crate::types::{ChatRequest, ChatResponse, Effort, ModelInfo, Part, Role, Stop, Turn, Usage};

pub const DEFAULT_BASE: &str = "https://api.anthropic.com/";
const API_VERSION: &str = "2023-06-01";
/// Server-side refusal fallback, routed by refusal category (`fallbacks: "default"`).
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
const MAX_ATTEMPTS: u32 = 5;
/// Tries of a model listing: a settings screen waits on it, so it gives up quickly.
const LIST_ATTEMPTS: u32 = 2;

pub struct ClaudeProvider {
    http: reqwest::Client,
    base: Url,
    key: String,
    /// On by default; switched off for this run if the API rejects the parameter for a model.
    fallbacks: AtomicBool,
    /// Set once the API refused the newer web search tool: the basic one is sent from then on.
    basic_search: AtomicBool,
}

impl ClaudeProvider {
    pub fn new(key: impl Into<String>) -> Result<Self, AiError> {
        Self::with_base(key, DEFAULT_BASE)
    }

    pub fn with_base(key: impl Into<String>, base: &str) -> Result<Self, AiError> {
        let key = key.into();
        if key.trim().is_empty() {
            return Err(AiError::NoKey);
        }
        let mut base = Url::parse(base).map_err(|e| AiError::BadRequest(format!("base URL: {e}")))?;
        if !base.path().ends_with('/') {
            let p = format!("{}/", base.path());
            base.set_path(&p);
        }
        let http = crate::http_client()
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(600))
            .user_agent(concat!("pitwall/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| AiError::Network(e.to_string()))?;
        Ok(Self {
            http,
            base,
            key,
            fallbacks: AtomicBool::new(true),
            basic_search: AtomicBool::new(false),
        })
    }

    /// Turns server-side refusal fallbacks off (they are on by default).
    pub fn without_fallbacks(self) -> Self {
        self.fallbacks.store(false, Ordering::Relaxed);
        self
    }

    fn url(&self, path: &str) -> Result<Url, AiError> {
        self.base
            .join(path)
            .map_err(|e| AiError::BadRequest(e.to_string()))
    }

    /// The request body for `/v1/messages`.
    pub fn body(&self, r: &ChatRequest, model: &ModelInfo) -> Value {
        let mut body = json!({
            "model": r.model,
            "max_tokens": model.cap_output(r.max_tokens),
            // The stable prefix (tools, then this system prompt) is cached across calls.
            "system": [{"type": "text", "text": r.system, "cache_control": {"type": "ephemeral"}}],
            "messages": r.turns.iter().map(message).collect::<Vec<_>>(),
        });
        if !r.tools.is_empty() {
            // A tool loop also caches its growing history (automatic breakpoint). Single-shot
            // calls skip it: their tail is unique, and writing it would only cost more.
            body["cache_control"] = json!({"type": "ephemeral"});
            body["tools"] = Value::Array(
                r.tools
                    .iter()
                    .map(|t| {
                        json!({"name": t.name, "description": t.description, "input_schema": t.input_schema, "strict": true})
                    })
                    .collect(),
            );
        }
        if let Some(ws) = r.web_search {
            // Searches run on Anthropic's side; a paused turn is sent back as it came.
            body["cache_control"] = json!({"type": "ephemeral"});
            let tool = self.web_search_tool(model, ws);
            match body.get_mut("tools").and_then(Value::as_array_mut) {
                Some(tools) => tools.push(tool),
                None => body["tools"] = json!([tool]),
            }
        }
        if r.thinking && model.adaptive_thinking() {
            body["thinking"] = json!({"type": "adaptive"});
        } else if !r.thinking
            && !matches!(r.effort, Some(Effort::Xhigh | Effort::Max))
            && model.supports(&["thinking", "types", "disabled"]).unwrap_or(model.id == "claude-sonnet-5")
        {
            body["thinking"] = json!({"type": "disabled"});
        }
        let mut output = Map::new();
        if let Some(e) = r.effort
            && model.effort(e)
        {
            output.insert("effort".into(), json!(e.as_str()));
        }
        if let Some(schema) = &r.output_schema
            && model.structured_outputs()
        {
            output.insert("format".into(), json!({"type": "json_schema", "schema": schema}));
        }
        if !output.is_empty() {
            body["output_config"] = Value::Object(output);
        }
        if self.fallbacks.load(Ordering::Relaxed) {
            body["fallbacks"] = json!("default");
        }
        body
    }

    /// The web search tool for a model. Claude 4.6 and later get the version that filters results
    /// with code before they reach the context (and leaves the filtered-out blocks out of the
    /// response); older models, or a model that refused it, get the basic search.
    fn web_search_tool(&self, model: &ModelInfo, ws: crate::types::WebSearch) -> Value {
        if self.basic_search.load(Ordering::Relaxed) || !filters_search_results(&model.id) {
            json!({"type": "web_search_20250305", "name": "web_search", "max_uses": ws.max_uses})
        } else {
            json!({
                "type": "web_search_20260318", "name": "web_search", "max_uses": ws.max_uses,
                "response_inclusion": "excluded"
            })
        }
    }

    async fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, AiError> {
        self.send_tries(method, path, body, MAX_ATTEMPTS).await
    }

    /// One request, tried up to `attempts` times while the service is busy or unreachable. A
    /// short try (listing models for a settings screen) waits at most two seconds between tries.
    async fn send_tries(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        attempts: u32,
    ) -> Result<Value, AiError> {
        let cap = if attempts < MAX_ATTEMPTS {
            Duration::from_secs(2)
        } else {
            Duration::from_secs(60)
        };
        let url = self.url(path)?;
        let pacer = crate::pace::pacer(&format!("claude|{url}"));
        let mut attempt = 0;
        loop {
            attempt += 1;
            pacer.wait().await;
            let mut req = self
                .http
                .request(method.clone(), url.clone())
                .header("x-api-key", &self.key)
                .header("anthropic-version", API_VERSION);
            let mut body_now = body.cloned();
            if let Some(b) = body_now.as_mut() {
                if self.fallbacks.load(Ordering::Relaxed) && b.get("fallbacks").is_some() {
                    req = req.header("anthropic-beta", FALLBACK_BETA);
                } else if let Some(o) = b.as_object_mut() {
                    o.remove("fallbacks");
                }
                req = req.json(b);
            }
            let result = match req.send().await {
                Ok(resp) => read(resp).await,
                Err(e) if e.is_timeout() || e.is_connect() || e.is_request() => {
                    Err(AiError::Network(e.to_string()))
                }
                Err(e) => Err(AiError::Network(e.to_string())),
            };
            match result {
                Ok(v) => {
                    pacer.ok();
                    return Ok(v);
                }
                Err(AiError::BadRequest(msg))
                    if body_now.as_ref().is_some_and(|b| b.get("fallbacks").is_some())
                        && msg.to_lowercase().contains("fallback") =>
                {
                    // This model does not take server-side fallbacks: send without them.
                    tracing::info!("refusal fallbacks not accepted; continuing without them: {msg}");
                    self.fallbacks.store(false, Ordering::Relaxed);
                }
                Err(e) if e.is_transient() && attempt < attempts => {
                    if let AiError::RateLimited { retry_after } = &e {
                        pacer.limited(*retry_after);
                    }
                    let wait = match &e {
                        AiError::RateLimited { retry_after: Some(d) } => *d,
                        _ => Duration::from_millis(1_000 * (1 << attempt)),
                    }
                    .min(cap);
                    tracing::warn!("AI request failed ({e}); retrying in {wait:?}");
                    tokio::time::sleep(wait).await;
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Input tokens a request would use, for cost estimates and budgets.
    pub async fn count_tokens(&self, r: &ChatRequest, model: &ModelInfo) -> Result<u64, AiError> {
        let full = self.body(r, model);
        let mut body =
            json!({"model": full["model"], "system": full["system"], "messages": full["messages"]});
        for key in ["tools", "thinking"] {
            if let Some(v) = full.get(key) {
                body[key] = v.clone();
            }
        }
        let v = self
            .send(reqwest::Method::POST, "v1/messages/count_tokens", Some(&body))
            .await?;
        Ok(v.get("input_tokens").and_then(Value::as_u64).unwrap_or(0))
    }
}

/// Whether a Claude model takes the web search versions with dynamic filtering (Claude 4.6 and
/// later, by the version in its id: `claude-opus-4-6`, `claude-sonnet-5-5`, `claude-fable-5-1`).
fn filters_search_results(id: &str) -> bool {
    let numbers: Vec<u32> = id
        .split(['-', '.', '@'])
        .filter_map(|p| p.parse::<u32>().ok())
        .filter(|n| *n < 100)
        .take(2)
        .collect();
    match numbers.as_slice() {
        [major, ..] if *major >= 5 => true,
        [4, minor, ..] => *minor >= 6,
        _ => false,
    }
}

fn message(t: &Turn) -> Value {
    let role = match t.role {
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    // An assistant turn goes back exactly as it came (thinking blocks must be unchanged).
    if t.role == Role::Assistant
        && let Some(raw) = &t.raw
    {
        return json!({"role": role, "content": raw});
    }
    let content: Vec<Value> = t
        .parts
        .iter()
        .map(|p| match p {
            Part::Text { text } => json!({"type": "text", "text": text}),
            Part::ToolCall { id, name, input } => {
                json!({"type": "tool_use", "id": id, "name": name, "input": input})
            }
            Part::ToolResult {
                id,
                content,
                is_error,
            } => {
                json!({"type": "tool_result", "tool_use_id": id, "content": content, "is_error": is_error})
            }
        })
        .collect();
    json!({"role": role, "content": content})
}

async fn read(resp: reqwest::Response) -> Result<Value, AiError> {
    let status = resp.status().as_u16();
    let retry_after = crate::pace::reset_after(resp.headers());
    let text = resp.text().await.map_err(|e| AiError::Network(e.to_string()))?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if (200..300).contains(&status) {
        return Ok(v);
    }
    let msg = v
        .pointer("/error/message")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| text.chars().take(300).collect());
    Err(match status {
        401 | 403 => AiError::Auth(msg),
        404 if msg.contains("model") => AiError::ModelUnavailable(msg),
        429 => AiError::RateLimited { retry_after },
        408 | 500 | 502 | 503 | 504 | 529 => AiError::Unavailable(format!("HTTP {status}: {msg}")),
        _ => AiError::BadRequest(format!("HTTP {status}: {msg}")),
    })
}

/// Parses a Messages API response.
pub fn parse_response(v: &Value) -> Result<ChatResponse, AiError> {
    let content = v
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| AiError::Invalid("response without content".into()))?;
    let parts = content
        .iter()
        .filter_map(|b| match b.get("type").and_then(Value::as_str) {
            Some("text") => Some(Part::text(
                b.get("text").and_then(Value::as_str).unwrap_or_default(),
            )),
            Some("tool_use") => Some(Part::ToolCall {
                id: b
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                name: b
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                input: b.get("input").cloned().unwrap_or(Value::Null),
            }),
            _ => None,
        })
        .collect();
    let stop = match v.get("stop_reason").and_then(Value::as_str) {
        Some("end_turn") | Some("stop_sequence") => Stop::EndTurn,
        Some("tool_use") => Stop::ToolUse,
        Some("max_tokens") => Stop::MaxTokens,
        Some("pause_turn") => Stop::PauseTurn,
        Some("refusal") => Stop::Refusal {
            category: v
                .pointer("/stop_details/category")
                .and_then(Value::as_str)
                .map(str::to_string),
        },
        other => Stop::Other(other.unwrap_or("unknown").to_string()),
    };
    let n = |k: &str| {
        v.pointer(&format!("/usage/{k}"))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    Ok(ChatResponse {
        parts,
        raw: Some(Value::Array(content.clone())),
        stop,
        usage: Usage {
            input_tokens: n("input_tokens"),
            output_tokens: n("output_tokens"),
            cache_read_tokens: n("cache_read_input_tokens"),
            cache_write_tokens: n("cache_creation_input_tokens"),
            web_searches: v
                .pointer("/usage/server_tool_use/web_search_requests")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        },
        model: v
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    })
}

fn model_info(m: &Value) -> Option<ModelInfo> {
    Some(ModelInfo {
        id: m.get("id")?.as_str()?.to_string(),
        display_name: m
            .get("display_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        created_at: m.get("created_at").and_then(Value::as_str).map(str::to_string),
        max_input_tokens: m.get("max_input_tokens").and_then(Value::as_u64),
        max_tokens: m.get("max_tokens").and_then(Value::as_u64),
        capabilities: m.get("capabilities").cloned().unwrap_or(Value::Null),
    })
}

#[async_trait]
impl Provider for ClaudeProvider {
    fn name(&self) -> &str {
        "anthropic"
    }

    fn is_local(&self) -> bool {
        false
    }

    async fn models(&self) -> Result<Vec<ModelInfo>, AiError> {
        let entry = crate::listing::entry("claude", self.base.as_str(), Some(&self.key));
        if let Some(l) = crate::listing::get(&entry, crate::listing::REMOTE_TTL) {
            return Ok(l);
        }
        let mut out = Vec::new();
        let mut after: Option<String> = None;
        for _ in 0..20 {
            let path = match &after {
                Some(id) => format!("v1/models?limit=100&after_id={id}"),
                None => "v1/models?limit=100".to_string(),
            };
            let v = self
                .send_tries(reqwest::Method::GET, &path, None, LIST_ATTEMPTS)
                .await?;
            let data = v
                .get("data")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            out.extend(data.iter().filter_map(model_info));
            let more = v.get("has_more").and_then(Value::as_bool).unwrap_or(false);
            after = v.get("last_id").and_then(Value::as_str).map(str::to_string);
            if !more || after.is_none() {
                break;
            }
        }
        crate::listing::put(entry, &out);
        Ok(out)
    }

    async fn chat(&self, request: &ChatRequest, model: &ModelInfo) -> Result<ChatResponse, AiError> {
        let body = self.body(request, model);
        let v = match self.send(reqwest::Method::POST, "v1/messages", Some(&body)).await {
            // The newer search tool refused for this model or account: once more with the basic one.
            Err(AiError::BadRequest(msg))
                if request.web_search.is_some()
                    && !self.basic_search.load(Ordering::Relaxed)
                    && [
                        "web_search",
                        "allowed_callers",
                        "response_inclusion",
                        "code_execution",
                    ]
                    .iter()
                    .any(|k| msg.contains(k)) =>
            {
                tracing::info!("web search with filtering not accepted ({msg}); using the basic search");
                self.basic_search.store(true, Ordering::Relaxed);
                let body = self.body(request, model);
                self.send(reqwest::Method::POST, "v1/messages", Some(&body))
                    .await?
            }
            other => other?,
        };
        parse_response(&v)
    }

    /// The Models API says whether a model takes web search; a listing without capabilities
    /// (an older API) is taken at its word that Claude can.
    fn web_search(&self, model: &ModelInfo) -> bool {
        model
            .supports(&["server_tools", "web_search"])
            .unwrap_or(model.capabilities.is_null())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Effort, ToolSpec};

    fn model(caps: Value) -> ModelInfo {
        ModelInfo {
            id: "m".into(),
            display_name: "M".into(),
            created_at: None,
            max_input_tokens: None,
            max_tokens: None,
            capabilities: caps,
        }
    }

    #[test]
    fn the_body_sends_only_what_the_model_supports() {
        let p = ClaudeProvider::with_base("k", "http://localhost:1").unwrap();
        let req = ChatRequest {
            model: "m".into(),
            system: "sys".into(),
            turns: vec![Turn::user("hi")],
            tools: vec![ToolSpec {
                name: "t".into(),
                description: "d".into(),
                input_schema: json!({"type": "object", "properties": {}, "required": [], "additionalProperties": false}),
            }],
            output_schema: Some(json!({"type": "object"})),
            max_tokens: 100,
            effort: Some(Effort::High),
            thinking: true,
            web_search: None,
        };
        let full = model(json!({
            "structured_outputs": {"supported": true},
            "thinking": {"supported": true, "types": {"adaptive": {"supported": true}}},
            "effort": {"supported": true, "high": {"supported": true}}
        }));
        let b = p.body(&req, &full);
        assert_eq!(b["thinking"], json!({"type": "adaptive"}));
        assert_eq!(b["output_config"]["effort"], "high");
        assert_eq!(b["output_config"]["format"]["type"], "json_schema");
        assert_eq!(b["tools"][0]["strict"], true);
        assert_eq!(b["fallbacks"], "default");
        assert_eq!(b["system"][0]["cache_control"]["type"], "ephemeral");
        let bare = p.body(&req, &model(Value::Null));
        assert!(bare.get("thinking").is_none() && bare.get("output_config").is_none());

        let mut replay = req;
        replay.thinking = false;
        replay.effort = Some(Effort::Low);
        let mut sonnet = full;
        sonnet.id = "claude-sonnet-5".into();
        assert_eq!(p.body(&replay, &sonnet)["thinking"], json!({"type": "disabled"}));
        sonnet.capabilities["thinking"]["types"]["disabled"] = json!({"supported": false});
        assert!(p.body(&replay, &sonnet).get("thinking").is_none());
    }

    #[test]
    fn web_search_goes_in_as_a_server_tool_without_a_forced_format() {
        let p = ClaudeProvider::new("k").unwrap();
        let req = ChatRequest {
            model: "claude-opus-5-5".into(),
            system: "sys".into(),
            turns: vec![Turn::user("research")],
            tools: Vec::new(),
            output_schema: None,
            max_tokens: 100,
            effort: None,
            thinking: false,
            web_search: Some(crate::types::WebSearch { max_uses: 12 }),
        };
        let mut m = model(json!({"server_tools": {"web_search": {"supported": true}}}));
        m.id = "claude-opus-5-5".into();
        assert!(p.web_search(&m));
        let b = p.body(&req, &m);
        assert_eq!(b["tools"][0]["type"], "web_search_20260318");
        assert_eq!(b["tools"][0]["max_uses"], 12);
        assert_eq!(b["tools"][0]["response_inclusion"], "excluded");
        assert!(
            b.get("output_config").is_none(),
            "citations and a forced format do not mix"
        );
        // Older models, or once the newer tool was refused, get the basic search.
        m.id = "claude-haiku-4-5-20251001".into();
        assert_eq!(p.body(&req, &m)["tools"][0]["type"], "web_search_20250305");
        for (id, newer) in [
            ("claude-sonnet-4-6", true),
            ("claude-opus-4-5-20251101", false),
            ("claude-fable-5-1", true),
            ("claude-haiku-5-5", true),
        ] {
            assert_eq!(filters_search_results(id), newer, "{id}");
        }
        assert!(!p.web_search(&model(
            json!({"server_tools": {"web_search": {"supported": false}}})
        )));
        // Searches are counted.
        let r = parse_response(&json!({
            "content": [{"type": "server_tool_use", "id": "s1", "name": "web_search", "input": {"query": "q"}},
                        {"type": "web_search_tool_result", "tool_use_id": "s1", "content": []},
                        {"type": "text", "text": "[1]", "citations": []}],
            "stop_reason": "end_turn", "model": "m",
            "usage": {"input_tokens": 10, "output_tokens": 5, "server_tool_use": {"web_search_requests": 3}}
        }))
        .unwrap();
        assert_eq!(r.usage.web_searches, 3);
        assert_eq!(r.text(), "[1]");
    }

    #[test]
    fn assistant_turns_go_back_verbatim() {
        let raw = json!([{"type": "thinking", "thinking": "", "signature": "sig"}, {"type": "tool_use", "id": "t1", "name": "x", "input": {}}]);
        let r = parse_response(&json!({
            "content": raw, "stop_reason": "tool_use", "model": "m",
            "usage": {"input_tokens": 10, "output_tokens": 5, "cache_read_input_tokens": 3}
        }))
        .unwrap();
        assert_eq!(r.stop, Stop::ToolUse);
        assert_eq!(r.usage.cache_read_tokens, 3);
        assert_eq!(message(&r.turn())["content"], raw);
        let refused = parse_response(
            &json!({"content": [], "stop_reason": "refusal", "stop_details": {"category": "cyber"}}),
        )
        .unwrap();
        assert_eq!(
            refused.stop,
            Stop::Refusal {
                category: Some("cyber".into())
            }
        );
    }
}
