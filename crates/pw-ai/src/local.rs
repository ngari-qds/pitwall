//! A local model runtime (Ollama's native API) for the "local only" privacy mode: nothing leaves
//! the machine.

use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use url::Url;

use crate::provider::{AiError, Provider};
use crate::types::{ChatRequest, ChatResponse, ModelInfo, Part, Role, Stop, Usage};

pub const DEFAULT_BASE: &str = "http://127.0.0.1:11434/";

/// One request to the local runtime at a time, from the whole app: several agents asking at once
/// make a slow machine load models side by side, run out of memory and stall or crash the runtime.
/// The others wait their turn.
static ONE_AT_A_TIME: std::sync::LazyLock<tokio::sync::Semaphore> =
    std::sync::LazyLock::new(|| tokio::sync::Semaphore::new(1));

/// How long the runtime keeps the model loaded after a call, so the next one does not reload it.
const KEEP_ALIVE: &str = "30m";
/// Retries while the runtime is busy or still loading the model, and the waits between them.
const BUSY_RETRIES: [u64; 3] = [5, 15, 45];

/// The context window a request needs: its prompt (about 3.5 characters a token) and its answer,
/// rounded up to a power of two, between 8,192 and 32,768 tokens. The runtime's own default (2,048
/// or 4,096) silently drops the start of a long prompt, and the model then answers something else.
fn context_for(r: &ChatRequest) -> u32 {
    let chars: usize = r.system.len()
        + r.turns
            .iter()
            .flat_map(|t| &t.parts)
            .map(|p| match p {
                Part::Text { text } => text.len(),
                Part::ToolResult { content, .. } => content.len(),
                Part::ToolCall { input, .. } => input.to_string().len(),
            })
            .sum::<usize>()
        + r.tools
            .iter()
            .map(|t| t.input_schema.to_string().len() + t.description.len())
            .sum::<usize>()
        + r.output_schema.as_ref().map_or(0, |s| s.to_string().len());
    let need = (chars as f64 / 3.5) as u32 + r.max_tokens.min(8_192) + 512;
    need.next_power_of_two().clamp(8_192, 32_768)
}

/// A reasoning model's `<think>…</think>` before its answer, removed.
fn without_thinking(text: &str) -> String {
    let mut out = text.to_string();
    while let (Some(a), Some(b)) = (out.find("<think>"), out.find("</think>")) {
        if b < a {
            break;
        }
        out.replace_range(a..b + "</think>".len(), "");
    }
    out.trim().to_string()
}

pub struct LocalProvider {
    http: reqwest::Client,
    base: Url,
}

impl LocalProvider {
    pub fn new(base: &str) -> Result<Self, AiError> {
        let base = Url::parse(base).map_err(|e| AiError::BadRequest(format!("base URL: {e}")))?;
        let http = crate::http_client()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(1_800))
            .build()
            .map_err(|e| AiError::Network(e.to_string()))?;
        Ok(Self { http, base })
    }

    fn body(r: &ChatRequest) -> Value {
        let mut messages = vec![json!({"role": "system", "content": r.system})];
        for t in &r.turns {
            match t.role {
                Role::User => {
                    for p in &t.parts {
                        match p {
                            Part::Text { text } => messages.push(json!({"role": "user", "content": text})),
                            Part::ToolResult { content, .. } => {
                                messages.push(json!({"role": "tool", "content": content}))
                            }
                            Part::ToolCall { .. } => {}
                        }
                    }
                }
                Role::Assistant => {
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
                            Part::ToolCall { name, input, .. } => {
                                Some(json!({"function": {"name": name, "arguments": input}}))
                            }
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
        let mut body = json!({
            "model": r.model,
            "messages": messages,
            "stream": false,
            "keep_alive": KEEP_ALIVE,
            "options": {"num_predict": r.max_tokens.min(8_192), "num_ctx": context_for(r)},
        });
        if let Some(schema) = &r.output_schema {
            body["format"] = schema.clone();
        }
        if !r.tools.is_empty() {
            body["tools"] = Value::Array(
                r.tools
                    .iter()
                    .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.input_schema}}))
                    .collect(),
            );
        }
        body
    }

    async fn call(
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
        if let Some(b) = body {
            req = req.json(b);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| AiError::Unavailable(format!("the local runtime is not reachable: {e}")))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| AiError::Network(e.to_string()))?;
        let v: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({"error": text.trim()}));
        if status.is_success() {
            Ok(v)
        } else {
            let msg = v
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("error")
                .to_string();
            Err(if status.is_server_error() || status.as_u16() == 429 {
                AiError::Unavailable(msg)
            } else {
                AiError::BadRequest(msg)
            })
        }
    }
}

#[async_trait]
impl Provider for LocalProvider {
    fn name(&self) -> &str {
        "local"
    }

    fn is_local(&self) -> bool {
        true
    }

    async fn models(&self) -> Result<Vec<ModelInfo>, AiError> {
        let entry = crate::listing::entry("ollama", self.base.as_str(), None);
        if let Some(l) = crate::listing::get(&entry, crate::listing::LOCAL_TTL) {
            return Ok(l);
        }
        let v = self.call(reqwest::Method::GET, "api/tags", None).await?;
        let list: Vec<ModelInfo> = v
            .get("models")
            .and_then(Value::as_array)
            .map(|ms| {
                ms.iter()
                    .filter_map(|m| {
                        let name = m.get("name")?.as_str()?.to_string();
                        Some(ModelInfo {
                            id: name.clone(),
                            display_name: name,
                            created_at: m.get("modified_at").and_then(Value::as_str).map(str::to_string),
                            max_input_tokens: None,
                            max_tokens: None,
                            // The runtime constrains output to a JSON schema through `format`.
                            capabilities: json!({"structured_outputs": {"supported": true}}),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        crate::listing::put(entry, &list);
        Ok(list)
    }

    async fn chat(&self, request: &ChatRequest, _model: &ModelInfo) -> Result<ChatResponse, AiError> {
        let _turn = ONE_AT_A_TIME
            .acquire()
            .await
            .map_err(|e| AiError::Unavailable(e.to_string()))?;
        let mut body = Self::body(request);
        let mut retries = BUSY_RETRIES.iter();
        let v = loop {
            match self.call(reqwest::Method::POST, "api/chat", Some(&body)).await {
                Ok(v) => break v,
                // A model without tool support answers without tools: the agent then writes the
                // answer from what it was given.
                Err(AiError::BadRequest(m))
                    if m.contains("does not support tools") && body.get("tools").is_some() =>
                {
                    body.as_object_mut().map(|o| o.remove("tools"));
                }
                // An older runtime takes only `"json"` as the format; the schema is in the prompt.
                Err(AiError::BadRequest(m))
                    if m.to_ascii_lowercase().contains("format")
                        && body.get("format").is_some_and(Value::is_object) =>
                {
                    body["format"] = json!("json");
                }
                // Busy, or still loading the model on a slow machine: wait and ask again.
                Err(AiError::Unavailable(m)) | Err(AiError::Network(m)) => match retries.next() {
                    Some(secs) => {
                        tracing::info!("the local runtime is busy ({m}); asking again in {secs}s");
                        tokio::time::sleep(Duration::from_secs(*secs)).await;
                    }
                    None => return Err(AiError::Unavailable(m)),
                },
                Err(e) => return Err(e),
            }
        };
        let msg = v.get("message").cloned().unwrap_or(Value::Null);
        let mut parts = Vec::new();
        if let Some(text) = msg.get("content").and_then(Value::as_str)
            && !text.trim().is_empty()
        {
            let text = without_thinking(text);
            if !text.is_empty() {
                parts.push(Part::text(&text));
            }
        }
        if let Some(calls) = msg.get("tool_calls").and_then(Value::as_array) {
            for (i, c) in calls.iter().enumerate() {
                parts.push(Part::ToolCall {
                    id: format!("call_{i}"),
                    name: c
                        .pointer("/function/name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    input: c.pointer("/function/arguments").cloned().unwrap_or(Value::Null),
                });
            }
        }
        let stop = if parts.iter().any(|p| matches!(p, Part::ToolCall { .. })) {
            Stop::ToolUse
        } else if v.get("done_reason").and_then(Value::as_str) == Some("length") {
            Stop::MaxTokens
        } else {
            Stop::EndTurn
        };
        let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
        Ok(ChatResponse {
            parts,
            raw: None,
            stop,
            usage: Usage {
                input_tokens: n("prompt_eval_count"),
                output_tokens: n("eval_count"),
                ..Usage::default()
            },
            model: request.model.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Turn;

    #[test]
    fn the_context_window_fits_the_prompt_and_thinking_is_dropped() {
        let mut r = ChatRequest {
            model: "qwen3".into(),
            system: "x".repeat(70_000),
            turns: vec![Turn::user("hello")],
            tools: Vec::new(),
            output_schema: None,
            max_tokens: 16_000,
            effort: None,
            thinking: false,
            web_search: None,
        };
        assert_eq!(context_for(&r), 32_768);
        r.system = "short".into();
        assert_eq!(context_for(&r), 16_384, "answer room plus a little prompt");
        r.max_tokens = 1_000;
        assert_eq!(context_for(&r), 8_192);
        let b = LocalProvider::body(&r);
        assert_eq!(b["keep_alive"], KEEP_ALIVE);
        assert_eq!(b["options"]["num_ctx"], 8_192);
        assert_eq!(
            without_thinking("<think>hmm, the user wants</think>\n{\"a\":1}"),
            "{\"a\":1}"
        );
        assert_eq!(without_thinking("{\"a\":1}"), "{\"a\":1}");
    }
}
