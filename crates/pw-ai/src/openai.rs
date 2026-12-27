//! Providers that speak the OpenAI-compatible Chat Completions API: OpenAI itself, and the many
//! services and local runtimes that offer the same API (Gemini, DeepSeek, Mistral, Groq, OpenRouter,
//! xAI, Together, LM Studio, Ollama's compatible endpoint, or any base URL you enter).
//!
//! Models are listed at run time from `GET models`. The final answer is constrained to the role's
//! JSON schema with `response_format` where the service supports it; when a service rejects that,
//! the request is sent once more with the schema in the system prompt instead, and the agent runner
//! validates the answer either way.

use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use url::Url;

use crate::provider::{AiError, Provider};
use crate::types::{ChatRequest, ChatResponse, ModelInfo, Part, Role, Stop, Usage};

/// How one OpenAI-compatible service is reached.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenAiConfig {
    /// The name in the transmission log and the keychain account (`"openai"`, `"groq"`, …).
    pub name: String,
    pub base: String,
    /// `None` for runtimes that need no key.
    pub key: Option<String>,
    /// Whether the service accepts `response_format: json_schema`.
    pub json_schema: bool,
    /// The request field for the output limit (`max_completion_tokens` on OpenAI, `max_tokens`
    /// elsewhere).
    pub max_tokens_field: String,
    /// Nothing leaves the machine (a runtime on this computer).
    pub local: bool,
    /// Gemini: models are listed through Gemini's own API, which says which ones can chat (its
    /// OpenAI-compatible list also has video, music and live-audio models, without dates); chat
    /// still goes through the OpenAI-compatible endpoint.
    pub gemini: bool,
}

pub struct OpenAiProvider {
    http: reqwest::Client,
    base: Url,
    config: OpenAiConfig,
    /// Models whose `json_schema` requests the service could not serve (a gateway error): their
    /// schema goes into the prompt from then on.
    no_schema: std::sync::Mutex<std::collections::HashSet<String>>,
}

/// Tries of one request before a busy or rate-limited service is given up on.
const MAX_ATTEMPTS: u32 = 5;
/// Tries of a model listing: a settings screen waits on it, so it gives up quickly.
const LIST_ATTEMPTS: u32 = 2;

/// Identifiers of models that cannot chat (embeddings, speech, images, moderation).
const NOT_CHAT: &[&str] = &[
    "embed",
    "whisper",
    "tts",
    "dall-e",
    "image",
    "moderation",
    "audio",
    "realtime",
    "-live",
    "transcribe",
    "lyria",
    "veo-",
    "imagen",
    "rerank",
    "guard",
    // Catalogs of many vendors (NVIDIA's build.nvidia.com among them) also list reward, safety,
    // vision, speech, image and retrieval models, which cannot answer a chat.
    "reward",
    "safety",
    "retriever",
    "clip",
    "diffusion",
    "kosmos",
    "deplot",
    "neva",
    "vila",
    "fuyu",
    "paligemma",
    "dinov",
    "grounding",
    "cosmos",
    "parakeet",
    "canary",
    "fastpitch",
    "ocdr",
    "yolox",
    "bge-",
    "colbert",
];

impl OpenAiProvider {
    pub fn new(config: OpenAiConfig) -> Result<Self, AiError> {
        let mut base = config.base.trim().to_string();
        if !base.ends_with('/') {
            base.push('/');
        }
        let base = Url::parse(&base).map_err(|e| AiError::BadRequest(format!("base URL: {e}")))?;
        if !config.local && config.key.as_deref().is_none_or(|k| k.trim().is_empty()) {
            return Err(AiError::NoKey);
        }
        let http = crate::http_client()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(600))
            .build()
            .map_err(|e| AiError::Network(e.to_string()))?;
        Ok(Self {
            http,
            base,
            config,
            no_schema: Default::default(),
        })
    }

    fn has_openrouter_tools(&self) -> bool {
        self.base.scheme() == "https" && self.base.host_str() == Some("openrouter.ai")
    }

    fn has_google_grounding(&self, model: &ModelInfo) -> bool {
        self.config.gemini
            && self.base.scheme() == "https"
            && self.base.host_str() == Some("generativelanguage.googleapis.com")
            && ["gemini-2.5-", "gemini-3", "gemini-4"].iter().any(|prefix| model.id.starts_with(prefix))
            && !["image", "audio", "tts", "live", "embedding", "robotics"]
                .iter().any(|part| model.id.contains(part))
    }

    /// The request body. `schema_in_format` sends the answer schema as `response_format`.
    pub fn body(&self, r: &ChatRequest, schema_in_format: bool) -> Value {
        self.body_with(r, schema_in_format, false)
    }

    /// The request body; `system_as_user` puts the instructions at the start of the first user
    /// message, for models that take no system message (Gemma on Gemini's API, some reasoning
    /// models).
    pub fn body_with(&self, r: &ChatRequest, schema_in_format: bool, system_as_user: bool) -> Value {
        let mut system = r.system.clone();
        if !schema_in_format && let Some(schema) = &r.output_schema {
            system.push_str("\n\nAnswer with only a JSON object that follows this JSON schema:\n");
            system.push_str(&schema.to_string());
        }
        let mut messages = if system_as_user {
            Vec::new()
        } else {
            vec![json!({"role": "system", "content": system})]
        };
        for t in &r.turns {
            match t.role {
                Role::User => {
                    let mut text = String::new();
                    for p in &t.parts {
                        match p {
                            Part::Text { text: s } => text.push_str(s),
                            Part::ToolResult { id, content, is_error } => messages.push(json!({
                                "role": "tool",
                                "tool_call_id": id,
                                "content": if *is_error { format!("ERROR: {content}") } else { content.clone() },
                            })),
                            Part::ToolCall { .. } => {}
                        }
                    }
                    if !text.is_empty() {
                        messages.push(json!({"role": "user", "content": text}));
                    }
                }
                Role::Assistant => {
                    // The service's own message goes back unchanged when we have it.
                    if let Some(raw) = t.raw.as_ref().filter(|v| v.get("role").is_some()) {
                        messages.push(raw.clone());
                        continue;
                    }
                    let text: String = t
                        .parts
                        .iter()
                        .filter_map(|p| match p {
                            Part::Text { text } => Some(text.as_str()),
                            _ => None,
                        })
                        .collect();
                    let calls: Vec<Value> = t
                        .parts
                        .iter()
                        .filter_map(|p| match p {
                            Part::ToolCall { id, name, input } => Some(json!({
                                "id": id, "type": "function",
                                "function": {"name": name, "arguments": input.to_string()}
                            })),
                            _ => None,
                        })
                        .collect();
                    let mut m = json!({"role": "assistant", "content": text});
                    if !calls.is_empty() {
                        m["tool_calls"] = Value::Array(calls);
                    }
                    messages.push(m);
                }
            }
        }
        if system_as_user {
            match messages
                .iter_mut()
                .find(|m| m["role"] == "user" && m["content"].is_string())
            {
                Some(first) => {
                    let text = format!("{system}\n\n{}", first["content"].as_str().unwrap_or_default());
                    first["content"] = json!(text);
                }
                None => messages.insert(0, json!({"role": "user", "content": system})),
            }
        }
        let mut body = json!({"model": r.model, "messages": messages});
        body[self.config.max_tokens_field.as_str()] = json!(r.max_tokens);
        if !r.tools.is_empty() {
            body["tools"] = Value::Array(
                r.tools
                    .iter()
                    .map(|t| {
                        json!({"type": "function", "function": {
                            "name": t.name, "description": t.description, "parameters": t.input_schema
                        }})
                    })
                    .collect(),
            );
        }
        if self.has_openrouter_tools() {
            // Explicit opt-in, even if the account enabled the legacy plugin by default.
            body["plugins"] = json!([{"id": "web", "enabled": false}]);
            if let Some(web) = r.web_search {
                let budget = web.max_uses.clamp(1, 20);
                let tools = body.as_object_mut().expect("request object")
                    .entry("tools").or_insert_with(|| json!([]));
                tools.as_array_mut().expect("tools array").extend([
                    json!({"type": "openrouter:web_search", "parameters": {
                        "engine": "exa", "max_uses": budget, "max_results": 5
                    }}),
                    json!({"type": "openrouter:web_fetch", "parameters": {
                        "engine": "openrouter", "max_uses": budget, "max_content_tokens": 3000
                    }}),
                ]);
                body["max_tool_calls"] = json!(budget);
            }
        }
        if schema_in_format && let Some(schema) = &r.output_schema {
            body["response_format"] = json!({
                "type": "json_schema",
                "json_schema": {"name": "answer", "strict": true, "schema": schema}
            });
        }
        // NVIDIA's hosted models reason before answering unless told not to (a button waits a
        // minute for that); the switch is their chat template's.
        if !r.thinking && self.thinking_switch() {
            body["chat_template_kwargs"] = json!({"enable_thinking": false});
        }
        body
    }

    /// Whether the service takes `chat_template_kwargs.enable_thinking` (NVIDIA's hosted models).
    fn thinking_switch(&self) -> bool {
        self.base
            .host_str()
            .is_some_and(|h| h.ends_with("api.nvidia.com"))
    }

    /// One request, through the service's pacer, retried when the service is busy or rate-limited
    /// (waiting as long as its reset headers say, else 2, 4, 8, 16 s) or the network hiccups.
    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, AiError> {
        let attempts = if self.config.local { 2 } else { MAX_ATTEMPTS };
        self.call_tries(method, path, body, attempts).await
    }

    /// [`Self::call`] with at most `attempts` tries; a short try waits at most two seconds.
    async fn call_tries(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        attempts: u32,
    ) -> Result<Value, AiError> {
        let pacer = crate::pace::pacer(&format!("{}|{}", self.config.name, self.base));
        let cap = if attempts < MAX_ATTEMPTS {
            Duration::from_secs(2)
        } else {
            Duration::from_secs(60)
        };
        let mut attempt = 0;
        loop {
            attempt += 1;
            if !self.config.local {
                pacer.wait().await;
            }
            match self.call_once(method.clone(), path, body).await {
                Ok(v) => {
                    pacer.ok();
                    return Ok(v);
                }
                Err(e) if e.is_transient() => {
                    // The pacer hears of a limit even on the last try, so the next request waits.
                    let asked = match &e {
                        AiError::RateLimited { retry_after } => {
                            pacer.limited(*retry_after);
                            *retry_after
                        }
                        _ => None,
                    };
                    if attempt >= attempts {
                        return Err(e);
                    }
                    let wait = asked.unwrap_or(Duration::from_secs(1 << attempt)).min(cap);
                    tracing::warn!(
                        "{} {path}: {e}; trying again in {wait:?} ({attempt}/{attempts})",
                        self.config.name
                    );
                    tokio::time::sleep(wait).await;
                }
                Err(e) => return Err(e),
            }
        }
    }

    async fn call_once(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, AiError> {
        let url = self
            .base
            .join(path)
            .map_err(|e| AiError::BadRequest(e.to_string()))?;
        let mut req = self.http.request(method, url);
        if let Some(k) = self.config.key.as_deref().filter(|k| !k.trim().is_empty()) {
            req = req.bearer_auth(k.trim());
        }
        if let Some(b) = body {
            req = req.json(b);
        }
        let resp = req.send().await.map_err(|e| {
            if self.config.local {
                AiError::Unavailable(format!("the local runtime is not reachable: {e}"))
            } else {
                AiError::Network(e.to_string())
            }
        })?;
        let status = resp.status();
        let retry_after = crate::pace::reset_after(resp.headers());
        let text = resp.text().await.map_err(|e| AiError::Network(e.to_string()))?;
        let v: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({"error": {"message": text}}));
        if status.is_success() {
            return Ok(v);
        }
        Err(classify(status.as_u16(), &v, retry_after))
    }
}

/// Unix seconds as an RFC 3339 date-time (UTC), so listed models sort by age like Claude's.
pub fn rfc3339(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        (rem % 3_600) / 60,
        rem % 60
    )
}

/// Reads a Chat Completions answer.
pub fn parse_response(v: &Value, asked: &str) -> Result<ChatResponse, AiError> {
    let choice = v
        .pointer("/choices/0")
        .ok_or_else(|| AiError::Unavailable("the answer has no choices".into()))?;
    let msg = choice.get("message").cloned().unwrap_or(Value::Null);
    if let Some(refusal) = msg
        .get("refusal")
        .and_then(Value::as_str)
        .filter(|r| !r.is_empty())
    {
        return Ok(ChatResponse {
            parts: vec![Part::text(refusal)],
            raw: None,
            stop: Stop::Refusal { category: None },
            usage: usage(v),
            model: v
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or(asked)
                .to_string(),
        });
    }
    let mut parts = Vec::new();
    if let Some(text) = msg
        .get("content")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
    {
        parts.push(Part::text(text));
    }
    if let Some(calls) = msg.get("tool_calls").and_then(Value::as_array) {
        for (i, c) in calls.iter().enumerate() {
            let args = c.pointer("/function/arguments");
            let input = match args {
                Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::String(s.clone())),
                Some(other) => other.clone(),
                None => json!({}),
            };
            parts.push(Part::ToolCall {
                id: c
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("call_{i}")),
                name: c
                    .pointer("/function/name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                input,
            });
        }
    }
    let finish = choice
        .get("finish_reason")
        .and_then(Value::as_str)
        .unwrap_or("stop");
    let stop = if parts.iter().any(|p| matches!(p, Part::ToolCall { .. })) {
        Stop::ToolUse
    } else {
        match finish {
            "length" => Stop::MaxTokens,
            "content_filter" => Stop::Refusal {
                category: Some("content_filter".into()),
            },
            "stop" | "end_turn" => Stop::EndTurn,
            other => Stop::Other(other.to_string()),
        }
    };
    Ok(ChatResponse {
        parts,
        raw: Some(msg),
        stop,
        usage: usage(v),
        model: v
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or(asked)
            .to_string(),
    })
}

fn usage(v: &Value) -> Usage {
    let n = |p: &str| v.pointer(p).and_then(Value::as_u64).unwrap_or(0);
    let cached = n("/usage/prompt_tokens_details/cached_tokens");
    Usage {
        input_tokens: n("/usage/prompt_tokens").saturating_sub(cached),
        output_tokens: n("/usage/completion_tokens"),
        cache_read_tokens: cached,
        cache_write_tokens: 0,
        web_searches: n("/usage/server_tool_use_details/web_search_requests"),
    }
}

#[async_trait]
impl Provider for OpenAiProvider {
    fn name(&self) -> &str {
        &self.config.name
    }

    /// OpenRouter server tools and Perplexity models with built-in search.
    fn web_search(&self, model: &ModelInfo) -> bool {
        self.has_openrouter_tools() || self.has_google_grounding(model)
            || (self.base.scheme() == "https" && self.base.host_str() == Some("api.perplexity.ai"))
    }

    fn is_local(&self) -> bool {
        self.config.local
    }

    async fn models(&self) -> Result<Vec<ModelInfo>, AiError> {
        let entry = crate::listing::entry("openai", self.base.as_str(), self.config.key.as_deref());
        let ttl = if self.config.local {
            crate::listing::LOCAL_TTL
        } else {
            crate::listing::REMOTE_TTL
        };
        if let Some(l) = crate::listing::get(&entry, ttl) {
            return Ok(l);
        }
        let list = if self.config.gemini {
            match self.gemini_models().await {
                Ok(l) if !l.is_empty() => l,
                Err(e @ AiError::Auth(_)) => return Err(e),
                other => {
                    tracing::debug!(
                        "{}: Gemini's own model list did not answer ({other:?}); using the compatible one",
                        self.config.name
                    );
                    self.compatible_models().await?
                }
            }
        } else {
            self.compatible_models().await?
        };
        crate::listing::put(entry, &list);
        Ok(list)
    }

    async fn chat(&self, request: &ChatRequest, model: &ModelInfo) -> Result<ChatResponse, AiError> {
        if request.web_search.is_some() && request.tools.is_empty() && self.has_google_grounding(model) {
            return self.gemini_grounded(request, model).await;
        }
        // Some services list a model but refuse `json_schema` for it, or take no system message
        // for it: ask again with the schema in the prompt, then with the instructions in the user
        // message (the runner validates the answer either way).
        let failed_before = self.no_schema.lock().is_ok_and(|n| n.contains(&request.model));
        let mut in_format = model.structured_outputs() && request.output_schema.is_some() && !failed_before;
        let mut system_as_user = false;
        loop {
            let mut body = self.body_with(request, in_format, system_as_user);
            // Never ask for more output than the model allows: a free-tier key is otherwise
            // rejected for exceeding the model's own limit, so a button returns nothing.
            body[self.config.max_tokens_field.as_str()] = json!(model.cap_output(request.max_tokens));
            // A schema request gets one try: a gateway that cannot serve it fails each retry
            // slowly (NVIDIA's answers 502 after 30 s), while the same request with the schema
            // in the prompt answers.
            let first = if in_format {
                self.call_tries(reqwest::Method::POST, "chat/completions", Some(&body), 1)
                    .await
            } else {
                self.call(reqwest::Method::POST, "chat/completions", Some(&body))
                    .await
            };
            let answer = match first {
                Err(AiError::RateLimited { .. }) if in_format => {
                    self.call(reqwest::Method::POST, "chat/completions", Some(&body))
                        .await
                }
                other => other,
            };
            match answer {
                Ok(v) => return parse_response(&v, &request.model),
                Err(AiError::Unavailable(msg)) if in_format => {
                    tracing::debug!(
                        "{} could not serve response_format for {} ({msg}); the schema goes in the prompt",
                        self.config.name,
                        request.model
                    );
                    if let Ok(mut n) = self.no_schema.lock() {
                        n.insert(request.model.clone());
                    }
                    in_format = false;
                }
                Err(AiError::BadRequest(msg)) if !system_as_user && refuses_system(&msg) => {
                    tracing::debug!(
                        "{} takes no system message for {} ({msg}); sending it as the user's",
                        self.config.name,
                        request.model
                    );
                    system_as_user = true;
                    in_format = false;
                }
                Err(AiError::BadRequest(msg)) if in_format => {
                    tracing::debug!(
                        "{} refused response_format ({msg}); retrying with the schema in the prompt",
                        self.config.name
                    );
                    in_format = false;
                }
                Err(e) => return Err(e),
            }
        }
    }
}

impl OpenAiProvider {
    async fn gemini_grounded(&self, request: &ChatRequest, model: &ModelInfo) -> Result<ChatResponse, AiError> {
        let key = self.config.key.as_deref().filter(|key| !key.trim().is_empty()).ok_or(AiError::NoKey)?;
        let mut url = self.base.join("../models/")
            .map_err(|error| AiError::BadRequest(error.to_string()))?;
        url.path_segments_mut().map_err(|()| AiError::BadRequest("invalid Gemini endpoint".into()))?
            .pop_if_empty().push(&format!("{}:generateContent", model.id));
        // A schema in the instructions works on Gemini versions where structured output and
        // grounding cannot share a request. The agent still validates the returned JSON.
        let compatible = self.body(request, false);
        let messages = compatible["messages"].as_array().ok_or_else(|| AiError::Invalid("missing conversation".into()))?;
        let contents: Vec<_> = messages.iter().filter_map(|message| {
            let role = match message["role"].as_str()? { "user" => "user", "assistant" => "model", _ => return None };
            Some(json!({ "role": role, "parts": [{ "text": message["content"].as_str()? }] }))
        }).collect();
        let body = json!({
            "systemInstruction": { "parts": [{ "text": messages[0]["content"] }] },
            "contents": contents,
            "tools": [{ "googleSearch": {} }, { "urlContext": {} }],
            "generationConfig": { "temperature": 0, "maxOutputTokens": model.cap_output(request.max_tokens) }
        });
        let response = self.http.post(url).header("x-goog-api-key", key.trim()).json(&body).send().await
            .map_err(|error| AiError::Network(error.to_string()))?;
        let status = response.status();
        let retry_after = crate::pace::reset_after(response.headers());
        let value: Value = response.json().await.map_err(|error| AiError::Invalid(error.to_string()))?;
        if !status.is_success() {
            return Err(classify(status.as_u16(), &value, retry_after));
        }
        parse_gemini_grounded(&value, &model.id)
    }

    /// The service's `models` list, chat models only.
    async fn compatible_models(&self) -> Result<Vec<ModelInfo>, AiError> {
        let v = self
            .call_tries(reqwest::Method::GET, "models", None, LIST_ATTEMPTS)
            .await?;
        let list = v
            .get("data")
            .or_else(|| v.get("models"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut out: Vec<ModelInfo> = list
            .iter()
            .filter_map(|m| {
                let raw = m.get("id").or_else(|| m.get("name"))?.as_str()?;
                let id = raw.strip_prefix("models/").unwrap_or(raw).to_string();
                let lower = id.to_ascii_lowercase();
                let text_output = m
                    .pointer("/architecture/output_modalities")
                    .or_else(|| m.get("output_modalities"))
                    .and_then(Value::as_array)
                    .is_none_or(|modes| modes.is_empty() || modes.iter().any(|mode| mode == "text"));
                if !text_output || NOT_CHAT.iter().any(|w| lower.contains(w)) {
                    return None;
                }
                Some(ModelInfo {
                    display_name: m
                        .get("display_name")
                        .or_else(|| m.get("displayName"))
                        .and_then(Value::as_str)
                        .unwrap_or(&id)
                        .to_string(),
                    created_at: m.get("created").and_then(Value::as_i64).map(rfc3339),
                    max_input_tokens: m
                        .get("context_length")
                        .or_else(|| m.get("context_window"))
                        .and_then(Value::as_u64),
                    max_tokens: None,
                    capabilities: json!({"structured_outputs": {"supported": self.config.json_schema}}),
                    id,
                })
            })
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    /// Gemini's own model list (`v1beta/models`, next to the OpenAI-compatible address): only the
    /// models that generate content, with their token limits.
    async fn gemini_models(&self) -> Result<Vec<ModelInfo>, AiError> {
        let key = self.config.key.as_deref().unwrap_or_default().trim().to_string();
        let mut out = Vec::new();
        let mut page: Option<String> = None;
        for _ in 0..5 {
            let mut url = self
                .base
                .join("../models")
                .map_err(|e| AiError::BadRequest(e.to_string()))?;
            url.query_pairs_mut().append_pair("pageSize", "1000");
            if let Some(t) = &page {
                url.query_pairs_mut().append_pair("pageToken", t);
            }
            let resp = self
                .http
                .get(url)
                .header("x-goog-api-key", &key)
                .timeout(Duration::from_secs(20))
                .send()
                .await
                .map_err(|e| AiError::Network(e.to_string()))?;
            let status = resp.status().as_u16();
            let text = resp.text().await.map_err(|e| AiError::Network(e.to_string()))?;
            let v: Value =
                serde_json::from_str(&text).unwrap_or_else(|_| json!({"error": {"message": text}}));
            if !(200..300).contains(&status) {
                return Err(classify(status, &v, None));
            }
            for m in v.get("models").and_then(Value::as_array).into_iter().flatten() {
                let Some(raw) = m.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let id = raw.strip_prefix("models/").unwrap_or(raw).to_string();
                let chats = m
                    .get("supportedGenerationMethods")
                    .and_then(Value::as_array)
                    .is_some_and(|ms| ms.iter().any(|x| x == "generateContent"));
                let lower = id.to_ascii_lowercase();
                if !chats || NOT_CHAT.iter().any(|w| lower.contains(w)) {
                    continue;
                }
                out.push(ModelInfo {
                    display_name: m
                        .get("displayName")
                        .and_then(Value::as_str)
                        .unwrap_or(&id)
                        .to_string(),
                    created_at: None,
                    max_input_tokens: m.get("inputTokenLimit").and_then(Value::as_u64),
                    max_tokens: m.get("outputTokenLimit").and_then(Value::as_u64),
                    capabilities: json!({"structured_outputs": {"supported": self.config.json_schema}}),
                    id,
                });
            }
            page = v
                .get("nextPageToken")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
                .map(str::to_string);
            if page.is_none() {
                break;
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }
}

fn parse_gemini_grounded(value: &Value, asked: &str) -> Result<ChatResponse, AiError> {
    let candidate = value.pointer("/candidates/0").ok_or_else(|| AiError::Refused {
        category: value.pointer("/promptFeedback/blockReason").and_then(Value::as_str).map(str::to_owned),
    })?;
    let text = candidate.pointer("/content/parts").and_then(Value::as_array).into_iter().flatten()
        .filter(|part| part["thought"] != true)
        .filter_map(|part| part["text"].as_str()).collect::<String>();
    let queries = candidate.pointer("/groundingMetadata/webSearchQueries").and_then(Value::as_array).into_iter().flatten()
        .filter_map(Value::as_str).map(str::trim).filter(|query| !query.is_empty())
        .collect::<std::collections::HashSet<_>>();
    let n = |field| value["usageMetadata"][field].as_u64().unwrap_or(0);
    let cache = n("cachedContentTokenCount");
    let stop = match candidate["finishReason"].as_str() {
        None | Some("STOP") => Stop::EndTurn,
        Some("MAX_TOKENS") => Stop::MaxTokens,
        Some(reason) => Stop::Refusal { category: Some(reason.to_owned()) },
    };
    Ok(ChatResponse {
        parts: vec![Part::text(text)],
        raw: None,
        stop,
        usage: Usage {
            input_tokens: n("promptTokenCount").saturating_sub(cache).saturating_add(n("toolUsePromptTokenCount")),
            output_tokens: n("candidatesTokenCount").saturating_add(n("thoughtsTokenCount")),
            cache_read_tokens: cache,
            cache_write_tokens: 0,
            web_searches: queries.len() as u64,
        },
        model: value["modelVersion"].as_str().unwrap_or(asked).to_owned(),
    })
}

/// The service's own words from an error body: `{"error": {"message"}}`, `{"error": "…"}`,
/// `{"message": "…"}`, or Gemini's `[{"error": {…}}]`.
fn error_text(v: &Value) -> String {
    let v = v.as_array().and_then(|a| a.first()).unwrap_or(v);
    v.pointer("/error/message")
        .and_then(Value::as_str)
        .or_else(|| v.get("error").and_then(Value::as_str))
        .or_else(|| v.get("message").and_then(Value::as_str))
        .or_else(|| v.get("detail").and_then(Value::as_str))
        .unwrap_or("error")
        .chars()
        .take(500)
        .collect()
}

/// How long a 429's body asks to wait (Gemini's `RetryInfo.retryDelay`, like `"36s"`).
fn retry_delay(v: &Value) -> Option<Duration> {
    fn find(v: &Value, depth: u8) -> Option<&str> {
        if depth > 6 {
            return None;
        }
        match v {
            Value::Object(o) => o
                .get("retryDelay")
                .and_then(Value::as_str)
                .or_else(|| o.values().find_map(|x| find(x, depth + 1))),
            Value::Array(a) => a.iter().find_map(|x| find(x, depth + 1)),
            _ => None,
        }
    }
    let s = find(v, 0)?.trim().trim_end_matches('s');
    s.parse::<f64>()
        .ok()
        .filter(|x| x.is_finite() && *x >= 0.0)
        .map(Duration::from_secs_f64)
}

/// An error answer as an [`AiError`]: a rejected key, a model this key cannot use (unknown to the
/// service, or a quota of zero on it), a rate limit, a busy service, or a refused request.
fn classify(status: u16, v: &Value, retry_after: Option<Duration>) -> AiError {
    let msg = error_text(v);
    let lower = msg.to_ascii_lowercase();
    let bad_key = [
        "api key not valid",
        "api_key_invalid",
        "invalid api key",
        "incorrect api key",
    ]
    .iter()
    .any(|w| lower.contains(w));
    match status {
        401 | 403 => AiError::Auth(msg),
        400 if bad_key => AiError::Auth(msg),
        404 if lower.contains("model") => AiError::ModelUnavailable(msg),
        // NVIDIA lists models its key does not serve: "Function '<id>': Not found for account".
        400 | 404 if lower.contains("not found for account") => AiError::ModelUnavailable(format!(
            "the service lists it but does not serve it to this key: {msg}"
        )),
        429 if lower.contains("limit: 0") => AiError::ModelUnavailable(format!(
            "its quota on this key is zero (a free key often does not include it): {msg}"
        )),
        // A daily quota (Gemini names it `…PerDay…`) is not over in a minute: another model may answer.
        429 if v.to_string().contains("PerDay") => AiError::ModelUnavailable(format!(
            "today's quota for this model on this key is used up: {msg}"
        )),
        429 if lower.contains("insufficient_quota") || lower.contains("exceeded your current quota") => {
            AiError::ModelUnavailable(format!(
                "the key has no quota left; check its plan and billing: {msg}"
            ))
        }
        429 => AiError::RateLimited {
            retry_after: retry_after.or_else(|| retry_delay(v)),
        },
        s if s >= 500 => AiError::Unavailable(msg),
        _ => AiError::BadRequest(msg),
    }
}

/// The service takes no system message for this model.
fn refuses_system(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    m.contains("instruction is not enabled")
        || (m.contains("system")
            && [
                "not supported",
                "does not support",
                "unsupported",
                "not allowed",
                "not enabled",
            ]
            .iter()
            .any(|w| m.contains(w)))
}

#[cfg(test)]
mod tests {

    #[test]
    fn catalogs_of_many_vendors_keep_only_chat_models() {
        let chat = |id: &str| !NOT_CHAT.iter().any(|w| id.to_ascii_lowercase().contains(w));
        for id in [
            "nvidia/nv-embedqa-e5-v5",
            "nvidia/llama-3.2-nv-rerankqa-1b-v2",
            "nvidia/llama-3.1-nemotron-70b-reward",
            "nvidia/llama-3.1-nemoguard-8b-content-safety",
            "meta/llama-guard-4-12b",
            "nvidia/neva-22b",
            "microsoft/kosmos-2",
            "stabilityai/stable-diffusion-3-medium",
            "nvidia/parakeet-ctc-1.1b-asr",
            "baai/bge-m3",
        ] {
            assert!(!chat(id), "{id} is not a chat model");
        }
        for id in [
            "meta/llama-3.3-70b-instruct",
            "nvidia/llama-3.3-nemotron-super-49b-v1",
            "deepseek-ai/deepseek-r1",
            "qwen/qwen3-235b-a22b",
            "mistralai/mistral-large-2-instruct",
            "openai/gpt-oss-120b",
            "moonshotai/kimi-k2-instruct",
        ] {
            assert!(chat(id), "{id} is a chat model");
        }
    }

    use super::*;
    use crate::types::{ToolSpec, Turn};

    fn provider(json_schema: bool) -> OpenAiProvider {
        OpenAiProvider::new(OpenAiConfig {
            name: "openai".into(),
            base: "https://api.example.com/v1".into(),
            key: Some("k".into()),
            json_schema,
            max_tokens_field: "max_completion_tokens".into(),
            local: false,
            gemini: false,
        })
        .unwrap()
    }

    fn request() -> ChatRequest {
        ChatRequest {
            model: "m".into(),
            system: "sys".into(),
            turns: vec![Turn::user("hello")],
            tools: vec![ToolSpec {
                name: "check_expression".into(),
                description: "compile".into(),
                input_schema: json!({"type": "object", "properties": {}, "required": [], "additionalProperties": false}),
            }],
            output_schema: Some(json!({"type": "object"})),
            max_tokens: 100,
            effort: None,
            thinking: true,
            web_search: None,
        }
    }

    #[test]
    fn bodies_carry_schema_tools_and_the_right_limit_field() {
        let p = provider(true);
        let b = p.body(&request(), true);
        assert_eq!(b["max_completion_tokens"], 100);
        assert_eq!(b["response_format"]["type"], "json_schema");
        assert_eq!(b["tools"][0]["function"]["name"], "check_expression");
        assert_eq!(b["messages"][0]["content"], "sys");
        let b = p.body(&request(), false);
        assert!(b.get("response_format").is_none());
        assert!(
            b["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("JSON schema")
        );
        assert!(
            b.get("chat_template_kwargs").is_none(),
            "only NVIDIA takes the switch"
        );
        // NVIDIA's models are told not to reason when the request asks for no thinking.
        let nvidia = OpenAiProvider::new(OpenAiConfig {
            base: "https://integrate.api.nvidia.com/v1/".into(),
            ..p.config.clone()
        })
        .unwrap();
        let quick = ChatRequest {
            thinking: false,
            ..request()
        };
        assert_eq!(
            nvidia.body(&quick, false)["chat_template_kwargs"]["enable_thinking"],
            false
        );
        assert!(
            nvidia
                .body(&request(), false)
                .get("chat_template_kwargs")
                .is_none()
        );
        // A key is required unless the runtime is local.
        assert!(matches!(
            OpenAiProvider::new(OpenAiConfig {
                key: None,
                ..p.config.clone()
            }),
            Err(AiError::NoKey)
        ));
    }

    #[test]
    fn errors_are_read_in_each_service_s_shape() {
        let wrapped = |code: u16, message: &str, details: Value| json!([{"error": {"code": code, "message": message, "details": details}}]);
        // Gemini: a wrong key is a 400, errors come in an array, the wait is in the body.
        assert!(matches!(
            classify(400, &wrapped(400, "API key not valid. Please pass a valid API key.", json!([])), None),
            AiError::Auth(m) if m.starts_with("API key not valid")
        ));
        let busy = wrapped(
            429,
            "Resource has been exhausted (e.g. check quota).",
            json!([{"@type": "type.googleapis.com/google.rpc.RetryInfo", "retryDelay": "36s"}]),
        );
        assert_eq!(
            classify(429, &busy, None),
            AiError::RateLimited {
                retry_after: Some(Duration::from_secs(36))
            }
        );
        let daily = wrapped(
            429,
            "Quota exceeded for metric: generate_content_free_tier_requests, limit: 50",
            json!([{"@type": "type.googleapis.com/google.rpc.QuotaFailure",
                    "violations": [{"quotaId": "GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]}]),
        );
        assert!(matches!(classify(429, &daily, None), AiError::ModelUnavailable(m) if m.contains("today")));
        assert!(matches!(
            classify(
                429,
                &wrapped(429, "Quota exceeded ..., limit: 0, model: x", json!([])),
                None
            ),
            AiError::ModelUnavailable(_)
        ));
        assert!(matches!(
            classify(
                404,
                &json!({"error": {"message": "The model `gpt-x` does not exist"}}),
                None
            ),
            AiError::ModelUnavailable(_)
        ));
        assert!(matches!(
            classify(
                404,
                &json!({"detail": "Function '2b2dcd47': Not found for account 'abc'"}),
                None
            ),
            AiError::ModelUnavailable(m) if m.contains("does not serve it")
        ));
        assert_eq!(
            classify(
                401,
                &json!({"error": {"message": "Incorrect API key provided"}}),
                None
            ),
            AiError::Auth("Incorrect API key provided".into())
        );
        assert!(
            matches!(classify(503, &json!({"message": "overloaded"}), None), AiError::Unavailable(m) if m == "overloaded")
        );
        assert!(refuses_system(
            "Developer instruction is not enabled for models/gemma-3-27b-it"
        ));
        assert!(refuses_system(
            "Unsupported value: 'messages[0].role' does not support 'system' with this model."
        ));
        assert!(!refuses_system(
            "JSON mode is not enabled for models/gemma-3-27b-it"
        ));
    }

    #[test]
    fn answers_tool_calls_and_refusals_are_read() {
        let v = json!({
            "model": "m-2",
            "choices": [{"finish_reason": "tool_calls", "message": {"role": "assistant", "content": null,
                "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "check_expression", "arguments": "{\"expression\":\"rank(close)\"}"}}]}}],
            "usage": {"prompt_tokens": 120, "completion_tokens": 30, "prompt_tokens_details": {"cached_tokens": 100}}
        });
        let r = parse_response(&v, "m").unwrap();
        assert_eq!(r.stop, Stop::ToolUse);
        assert_eq!(r.model, "m-2");
        assert_eq!(
            (
                r.usage.input_tokens,
                r.usage.cache_read_tokens,
                r.usage.output_tokens
            ),
            (20, 100, 30)
        );
        let Part::ToolCall { input, .. } = &r.parts[0] else {
            panic!()
        };
        assert_eq!(input["expression"], "rank(close)");
        // The service's own message is echoed back on the next turn.
        let mut req = request();
        req.turns.push(r.turn());
        let b = provider(true).body(&req, true);
        assert_eq!(b["messages"][2]["tool_calls"][0]["id"], "c1");

        let v = json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "{\"a\":1}"}}]});
        let r = parse_response(&v, "m").unwrap();
        assert_eq!(
            (r.stop.clone(), r.text()),
            (Stop::EndTurn, "{\"a\":1}".to_string())
        );
        let v = json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "refusal": "no"}}]});
        assert!(matches!(
            parse_response(&v, "m").unwrap().stop,
            Stop::Refusal { .. }
        ));
    }

    #[test]
    fn unix_times_become_dates() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_715_367_049), "2024-05-10T18:50:49Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
    }
}
