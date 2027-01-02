//! The agent runner: one role, a frozen prompt, an allowed set of tools, a JSON answer schema and a
//! token budget. The loop is append-only (history is never edited), every call is reported to the
//! usage sink for the transmission log, every tool input and the final answer are validated.

use async_trait::async_trait;
use serde_json::Value;

use crate::provider::{AiError, Provider};
use crate::schema;
use crate::types::{ChatRequest, Effort, ModelInfo, Part, Role, Stop, ToolSpec, Turn, Usage};

/// What an agent is allowed to do.
#[derive(Debug, Clone)]
pub struct AgentSpec {
    /// `"strategist"`, `"engineer"`, …
    pub role: String,
    /// Bumped whenever the prompt or schema changes; kept with every decision.
    pub prompt_version: u32,
    pub system: String,
    pub output_schema: Value,
    pub tools: Vec<ToolSpec>,
    /// Tool round trips allowed before the agent must answer.
    pub max_tool_rounds: usize,
    pub max_tokens: u32,
    pub effort: Effort,
    pub thinking: bool,
    /// Input plus output tokens available for starting and continuing requests. Provider-side
    /// tools can take the final request over this threshold before usage is reported.
    pub token_budget: u64,
    /// Let the agent search the web where its provider can ([`Provider::web_search`]); it is
    /// left out, without failing, where the provider cannot.
    pub web_search: Option<crate::types::WebSearch>,
}

/// Runs the tools an agent calls. Errors go back to the model as tool errors.
#[async_trait]
pub trait ToolHost: Send + Sync {
    /// Opt in only when independent calls can run concurrently without changing their meaning.
    fn independent(&self, _name: &str) -> bool {
        false
    }

    async fn call(&self, name: &str, input: &Value) -> Result<Value, String>;
}

/// A host for agents with no tools.
pub struct NoTools;

#[async_trait]
impl ToolHost for NoTools {
    async fn call(&self, name: &str, _: &Value) -> Result<Value, String> {
        Err(format!("unknown tool {name}"))
    }
}

/// One provider call, for the transmission log.
#[derive(Debug, Clone)]
pub struct CallRecord {
    pub provider: String,
    pub model: String,
    pub feature: String,
    pub usage: Usage,
    /// The start of what was sent.
    pub payload_preview: String,
    /// The start of what came back: the answer's text, the tools it called, or the error.
    pub response_preview: String,
    /// The provider answered (false: the request failed, and `response_preview` says why).
    pub ok: bool,
}

pub trait UsageSink: Send + Sync {
    fn record(&self, call: &CallRecord);
}

/// The start of what a model answered: its text, else the tools it called.
fn response_preview(resp: &crate::types::ChatResponse) -> String {
    let text = resp.text();
    if !text.trim().is_empty() {
        return preview(&text);
    }
    let tools: Vec<String> = resp
        .parts
        .iter()
        .filter_map(|p| match p {
            crate::types::Part::ToolCall { name, input, .. } => Some(format!("{name}({input})")),
            _ => None,
        })
        .collect();
    if tools.is_empty() {
        "(no text)".into()
    } else {
        preview(&format!("tools: {}", tools.join("; ")))
    }
}

/// A sink that drops records (tests).
pub struct NoLog;

impl UsageSink for NoLog {
    fn record(&self, _: &CallRecord) {}
}

#[derive(Debug, Clone)]
pub struct AgentRun {
    pub output: Value,
    pub provider: String,
    /// The model that answered last.
    pub model: String,
    pub prompt_version: u32,
    pub usage: Usage,
    pub calls: u32,
    pub tool_calls: u32,
    /// Searches in the conversation that produced the answer, excluding discarded attempts.
    pub answer_searches: u64,
}

const PREVIEW: usize = 2_000;

/// What the model is told once its tool rounds are spent.
const NO_ROUNDS_LEFT: &str =
    "You have no tool rounds left. Answer now, with only the JSON the schema asks for, from what you have.";

fn preview(s: &str) -> String {
    s.chars().take(PREVIEW).collect()
}

async fn tool_result(host: &dyn ToolHost, spec: &AgentSpec, call: (&str, &str, &Value), spent: bool) -> Part {
    let (id, name, input) = call;
    let outcome = match spec.tools.iter().find(|tool| tool.name == name) {
        _ if spent => Err(NO_ROUNDS_LEFT.to_string()),
        None => Err(format!("{name} is not one of your tools")),
        Some(tool) => match schema::validate(&tool.input_schema, input) {
            Err(e) => Err(format!("invalid input: {e}")),
            Ok(()) => host.call(name, input).await,
        },
    };
    let (content, is_error) = match outcome {
        Ok(value) => (value.to_string(), false),
        Err(error) => (error, true),
    };
    Part::ToolResult { id: id.into(), content, is_error }
}

/// Runs `spec` on `input` with `model`.
pub async fn run(
    provider: &dyn Provider,
    model: &ModelInfo,
    spec: &AgentSpec,
    input: &str,
    host: &dyn ToolHost,
    sink: &dyn UsageSink,
) -> Result<AgentRun, AiError> {
    // A searching agent cites its sources, and the API does not hold a cited answer to a schema:
    // the schema then goes into the prompt, and the answer is checked here as always.
    let searching = spec.web_search.filter(|_| provider.web_search(model));
    let structured = model.structured_outputs() && searching.is_none();
    let mut system = spec.system.clone();
    if !structured {
        // Without enforced structured outputs, the schema goes into the (still frozen) prompt.
        system.push_str("\n\nAnswer with only a JSON object that follows this JSON schema:\n");
        system.push_str(&spec.output_schema.to_string());
    }
    let mut turns = vec![Turn::user(input)];
    let mut usage = Usage::default();
    let mut calls = 0u32;
    let mut tool_calls = 0u32;
    let mut rounds = 0usize;
    let mut repairs = 0;
    let mut truncation_retries = 0u32;
    let mut answer_searches = 0u64;
    let mut last_preview = preview(input);
    let call_limit = spec.max_tool_rounds.saturating_add(5);
    loop {
        if calls as usize >= call_limit {
            return Err(AiError::Invalid("Model did not finish within the request limit".into()));
        }
        let remaining = spec.token_budget.saturating_sub(usage.total());
        if remaining == 0 {
            return Err(AiError::Budget(spec.token_budget));
        }
        let low_budget = calls > 0 && remaining < spec.token_budget / 2;
        // A provider continuation can bind signed thinking blocks to the original request.
        // Keep its system, effort and thinking settings stable when replaying native history.
        let native_history = turns.iter().any(|turn| turn.raw.is_some());
        let concise = (truncation_retries > 0 || low_budget) && !native_history;
        // Start small for latency. Give a truncated answer more room on the same model
        // without exceeding the model limit or the remaining task budget.
        let output_limit = if truncation_retries == 0 {
            spec.max_tokens
        } else {
            spec.max_tokens.saturating_mul(1 << truncation_retries).min(32_768).max(spec.max_tokens)
        };
        let request = ChatRequest {
            model: model.id.clone(),
            system: if concise {
                format!("{system}\n\nFinish promptly. Return the smallest complete JSON answer the schema and task allow. Keep evidence requirements and use concise field values.")
            } else {
                system.clone()
            },
            turns: turns.clone(),
            tools: spec.tools.clone(),
            output_schema: searching.is_none().then(|| spec.output_schema.clone()),
            max_tokens: model.cap_output(output_limit).min(u32::try_from(remaining).unwrap_or(u32::MAX)),
            effort: Some(if concise { Effort::Low } else { spec.effort }),
            thinking: spec.thinking && !concise,
            web_search: searching,
        };
        let resp = match provider.chat(&request, model).await {
            Ok(r) => r,
            Err(e) => {
                // A failed request is logged too, with why.
                sink.record(&CallRecord {
                    provider: provider.name().to_string(),
                    model: model.id.clone(),
                    feature: format!("crew.{}", spec.role),
                    usage: Usage::default(),
                    payload_preview: last_preview.clone(),
                    response_preview: preview(&e.to_string()),
                    ok: false,
                });
                return Err(e);
            }
        };
        calls += 1;
        usage.add(&resp.usage);
        let searches_before_response = answer_searches;
        answer_searches = answer_searches.saturating_add(resp.usage.web_searches);
        sink.record(&CallRecord {
            provider: provider.name().to_string(),
            model: if resp.model.is_empty() {
                model.id.clone()
            } else {
                resp.model.clone()
            },
            feature: format!("crew.{}", spec.role),
            usage: resp.usage,
            payload_preview: last_preview.clone(),
            response_preview: response_preview(&resp),
            ok: true,
        });
        match &resp.stop {
            Stop::Refusal { category } => {
                return Err(AiError::Refused {
                    category: category.clone(),
                });
            }
            Stop::ToolUse => {
                if usage.total() >= spec.token_budget {
                    return Err(AiError::Budget(spec.token_budget));
                }
                rounds += 1;
                // The rounds are spent: the model is told to answer with what it has (one grace
                // round, whose tool calls are refused), and only then does the run fail.
                let spent = rounds > spec.max_tool_rounds;
                if rounds > spec.max_tool_rounds + 1 {
                    return Err(AiError::Invalid(format!(
                        "more than {} tool rounds",
                        spec.max_tool_rounds
                    )));
                }
                let call_parts: Vec<_> = resp.parts.iter().filter_map(|part| {
                    match part {
                        Part::ToolCall { id, name, input } => Some((id.as_str(), name.as_str(), input)),
                        _ => None,
                    }
                }).collect();
                let mut results = Vec::with_capacity(call_parts.len() + 1);
                let mut remaining_calls = call_parts.as_slice();
                while let Some((first, rest)) = remaining_calls.split_first() {
                    let run = |call| tool_result(host, spec, call, spent);
                    match remaining_calls {
                        [a, b, c, rest @ ..] if !spent && [a, b, c].iter().all(|call| host.independent(call.1)) => {
                            let (a, b, c) = tokio::join!(run(*a), run(*b), run(*c));
                            results.extend([a, b, c]);
                            remaining_calls = rest;
                        }
                        [a, b, rest @ ..] if !spent && host.independent(a.1) && host.independent(b.1) => {
                            let (a, b) = tokio::join!(run(*a), run(*b));
                            results.extend([a, b]);
                            remaining_calls = rest;
                        }
                        _ => {
                            results.push(run(*first).await);
                            remaining_calls = rest;
                        }
                    }
                }
                tool_calls += call_parts.len() as u32;
                let names: Vec<_> = call_parts.iter().map(|call| call.1).collect();
                if rounds >= spec.max_tool_rounds {
                    results.push(Part::text(NO_ROUNDS_LEFT));
                }
                turns.push(resp.turn());
                // Every result goes back in one message.
                turns.push(Turn {
                    role: Role::User,
                    parts: results,
                    raw: None,
                });
                last_preview = format!("tool results: {}", names.join(", "));
            }
            Stop::PauseTurn => {
                turns.push(resp.turn());
            }
            Stop::EndTurn | Stop::MaxTokens | Stop::Other(_) => {
                let text = resp.text();
                let checked = schema::parse_json(&text)
                    .and_then(|v| schema::validate(&spec.output_schema, &v).map(|()| v));
                let truncated = resp.stop == Stop::MaxTokens;
                match checked {
                    Ok(output) => {
                        return Ok(AgentRun {
                            output,
                            provider: provider.name().to_string(),
                            model: if resp.model.is_empty() {
                                model.id.clone()
                            } else {
                                resp.model
                            },
                            prompt_version: spec.prompt_version,
                            usage,
                            calls,
                            tool_calls,
                            answer_searches,
                        });
                    }
                    Err(_) if truncated && truncation_retries < 2 && usage.total() < spec.token_budget => {
                        // Retry from the last complete turn. A cut-off tool call or JSON fragment
                        // cannot safely be appended to provider history.
                        truncation_retries += 1;
                        answer_searches = searches_before_response;
                        last_preview = "compact retry after truncated output".into();
                    }
                    Err(_) if truncated && usage.total() >= spec.token_budget => {
                        return Err(AiError::Budget(spec.token_budget));
                    }
                    Err(_) if truncated => return Err(AiError::Truncated),
                    Err(e) if repairs == 0 => {
                        if usage.total() >= spec.token_budget {
                            return Err(AiError::Budget(spec.token_budget));
                        }
                        repairs += 1;
                        turns.push(Turn {
                            role: Role::Assistant,
                            parts: vec![Part::text(text.chars().take(6_000).collect::<String>())],
                            raw: None,
                        });
                        let issue = preview(&e.to_string());
                        let ask = format!(
                            "The answer failed schema validation ({issue}). Return the corrected JSON object using the available evidence."
                        );
                        last_preview = preview(&ask);
                        turns.push(Turn::user(ask));
                    }
                    Err(e) => return Err(AiError::Invalid(e)),
                }
            }
        }
    }
}
