#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The Claude provider and the agent runner against a local stand-in for the Messages and Models
//! APIs: model listing with pagination, a tool round trip, verbatim assistant turns, a rate-limit
//! retry, refusal-fallback negotiation, schema repair and budgets.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use pw_ai::agent::{self, AgentSpec, CallRecord, ToolHost, UsageSink};
use pw_ai::schema::object;
use pw_ai::{AiError, ClaudeProvider, Effort, Provider, ToolSpec, models};
use serde_json::{Value, json};

#[derive(Default)]
struct Seen {
    bodies: Vec<Value>,
    headers: Vec<HeaderMap>,
    /// Scripted answers for `/v1/messages`, in order.
    script: Vec<(u16, Value)>,
}

type Shared = Arc<Mutex<Seen>>;

async fn list_models(headers: HeaderMap, axum::extract::RawQuery(q): axum::extract::RawQuery) -> Response {
    assert_eq!(headers.get("x-api-key").unwrap(), "test-key");
    let caps = json!({
        "structured_outputs": {"supported": true},
        "thinking": {"supported": true, "types": {"adaptive": {"supported": true}}},
        "effort": {"supported": true, "low": {"supported": true}, "medium": {"supported": true}, "high": {"supported": true}}
    });
    if q.unwrap_or_default().contains("after_id") {
        axum::Json(json!({"data": [
            {"id": "family-opus-new", "display_name": "New", "created_at": "2026-09-01T00:00:00Z", "max_input_tokens": 1000000, "max_tokens": 128000, "capabilities": caps}
        ], "has_more": false, "last_id": "family-opus-new"}))
        .into_response()
    } else {
        axum::Json(json!({"data": [
            {"id": "family-opus-old", "display_name": "Old", "created_at": "2025-01-01T00:00:00Z", "capabilities": caps},
            {"id": "family-haiku-x", "display_name": "Small", "created_at": "2026-10-01T00:00:00Z", "capabilities": caps}
        ], "has_more": true, "last_id": "family-haiku-x"}))
        .into_response()
    }
}

async fn messages(
    State(s): State<Shared>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    let mut s = s.lock().unwrap();
    s.bodies.push(body);
    s.headers.push(headers);
    let (status, answer) = s.script.remove(0);
    let mut resp = (StatusCode::from_u16(status).unwrap(), axum::Json(answer)).into_response();
    if status == 429 {
        resp.headers_mut().insert("retry-after", "0".parse().unwrap());
    }
    resp
}

async fn serve(script: Vec<(u16, Value)>) -> (String, Shared) {
    let state: Shared = Arc::new(Mutex::new(Seen {
        script,
        ..Seen::default()
    }));
    let app = Router::new()
        .route("/v1/models", get(list_models))
        .route("/v1/messages", post(messages))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/"), state)
}

struct Lookup;

#[async_trait::async_trait]
impl ToolHost for Lookup {
    async fn call(&self, name: &str, input: &Value) -> Result<Value, String> {
        assert_eq!(name, "search_fields");
        Ok(json!({"fields": [{"id": "assets", "query": input["query"]}]}))
    }
}

#[derive(Default)]
struct Log(Mutex<Vec<CallRecord>>);

impl UsageSink for Log {
    fn record(&self, call: &CallRecord) {
        self.0.lock().unwrap().push(call.clone());
    }
}

fn spec() -> AgentSpec {
    AgentSpec {
        role: "engineer".into(),
        prompt_version: 1,
        system: "You write alpha expressions.".into(),
        output_schema: object(json!({"drafts": {"type": "array", "items": object(json!({
            "expression": {"type": "string"}, "rationale": {"type": "string"}
        }))}})),
        tools: vec![ToolSpec {
            name: "search_fields".into(),
            description: "Search the field catalog.".into(),
            input_schema: object(json!({"query": {"type": "string"}})),
        }],
        max_tool_rounds: 3,
        max_tokens: 4_000,
        effort: Effort::Medium,
        thinking: true,
        token_budget: 10_000,
        web_search: None,
    }
}

fn usage(i: u64, o: u64) -> Value {
    json!({"input_tokens": i, "output_tokens": o, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0})
}

#[tokio::test]
async fn an_agent_uses_a_tool_then_answers_in_schema() {
    let thinking = json!({"type": "thinking", "thinking": "", "signature": "opaque-signature"});
    let first = json!({
        "model": "family-opus-new", "stop_reason": "tool_use", "usage": usage(100, 20),
        "content": [thinking, {"type": "tool_use", "id": "toolu_1", "name": "search_fields", "input": {"query": "profitability"}}]
    });
    let answer = json!({"drafts": [{"expression": "rank(operating_income / assets)", "rationale": "Profitable firms."}]});
    let second = json!({
        "model": "family-opus-new", "stop_reason": "end_turn", "usage": usage(150, 40),
        "content": [{"type": "text", "text": answer.to_string()}]
    });
    let (base, seen) = serve(vec![
        (
            429,
            json!({"type": "error", "error": {"type": "rate_limit_error", "message": "slow down"}}),
        ),
        (200, first.clone()),
        (200, second),
    ])
    .await;
    let provider = ClaudeProvider::with_base("test-key", &base).unwrap();

    let listed = provider.models().await.unwrap();
    assert_eq!(listed.len(), 3, "both pages");
    let model = models::pick(&listed, None).unwrap();
    assert_eq!(model.id, "family-opus-new", "newest of the most capable family");

    let log = Log::default();
    let run = agent::run(
        &provider,
        model,
        &spec(),
        "Two ideas for USA fundamentals.",
        &Lookup,
        &log,
    )
    .await
    .unwrap();
    assert_eq!(run.output, answer);
    assert_eq!((run.calls, run.tool_calls), (2, 1));
    assert_eq!(run.usage.total(), 310);
    let records = log.0.lock().unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].feature, "crew.engineer");
    assert!(records[0].payload_preview.contains("USA fundamentals"));

    let s = seen.lock().unwrap();
    assert_eq!(s.bodies.len(), 3, "one retry after the rate limit");
    let b = &s.bodies[2];
    assert_eq!(b["model"], "family-opus-new");
    assert_eq!(b["thinking"]["type"], "adaptive");
    assert_eq!(b["output_config"]["effort"], "medium");
    assert_eq!(b["output_config"]["format"]["type"], "json_schema");
    assert_eq!(b["tools"][0]["strict"], true);
    assert_eq!(b["fallbacks"], "default");
    assert_eq!(
        s.headers[2].get("anthropic-beta").unwrap(),
        "server-side-fallback-2026-07-01"
    );
    assert_eq!(s.headers[2].get("anthropic-version").unwrap(), "2023-06-01");
    // History is append-only and the assistant turn goes back exactly as received.
    let msgs = b["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[1]["content"], first["content"]);
    assert_eq!(msgs[2]["content"][0]["type"], "tool_result");
    assert_eq!(msgs[2]["content"][0]["tool_use_id"], "toolu_1");
    assert_eq!(
        s.bodies[1]["messages"], s.bodies[0]["messages"],
        "the retry resends the same request"
    );
}

#[tokio::test]
async fn fallbacks_are_dropped_when_a_model_does_not_take_them() {
    let ok = json!({"model": "m", "stop_reason": "end_turn", "usage": usage(10, 5),
                    "content": [{"type": "text", "text": "{\"drafts\": []}"}]});
    let (base, seen) = serve(vec![
        (400, json!({"type": "error", "error": {"type": "invalid_request_error", "message": "fallbacks: not supported for this model"}})),
        (200, ok.clone()),
        (200, ok),
    ])
    .await;
    let provider = ClaudeProvider::with_base("test-key", &base).unwrap();
    let model = pw_ai::ModelInfo {
        id: "m".into(),
        display_name: "m".into(),
        created_at: None,
        max_input_tokens: None,
        max_tokens: None,
        capabilities: Value::Null,
    };
    let mut no_tools = spec();
    no_tools.tools.clear();
    agent::run(&provider, &model, &no_tools, "x", &pw_ai::NoTools, &pw_ai::NoLog)
        .await
        .unwrap();
    agent::run(&provider, &model, &no_tools, "y", &pw_ai::NoTools, &pw_ai::NoLog)
        .await
        .unwrap();
    let s = seen.lock().unwrap();
    assert!(s.bodies[0].get("fallbacks").is_some());
    assert!(s.bodies[1].get("fallbacks").is_none() && s.headers[1].get("anthropic-beta").is_none());
    assert!(
        s.bodies[2].get("fallbacks").is_none(),
        "remembered for later calls"
    );
    // Without structured outputs the schema travels in the system prompt instead.
    assert!(s.bodies[1].get("output_config").is_none());
    assert!(
        s.bodies[1]["system"][0]["text"]
            .as_str()
            .unwrap()
            .contains("JSON schema")
    );
}

#[tokio::test]
async fn bad_answers_get_one_repair_then_fail_and_refusals_surface() {
    let bad = json!({"model": "m", "stop_reason": "end_turn", "usage": usage(10, 5),
                     "content": [{"type": "text", "text": "{\"drafts\": [{\"expression\": 1}]}"}]});
    let refusal = json!({"model": "m", "stop_reason": "refusal", "stop_details": {"category": "general_harms"},
                         "usage": usage(10, 0), "content": []});
    let huge = json!({"model": "m", "stop_reason": "end_turn", "usage": usage(9_000, 2_000),
                      "content": [{"type": "text", "text": "{\"drafts\": []}"}]});
    let (base, seen) = serve(vec![(200, bad.clone()), (200, bad), (200, refusal), (200, huge)]).await;
    let provider = ClaudeProvider::with_base("test-key", &base)
        .unwrap()
        .without_fallbacks();
    let listed = provider.models().await.unwrap();
    let model = models::pick(&listed, None).unwrap();
    let mut s = spec();
    s.tools.clear();
    let err = agent::run(&provider, model, &s, "x", &pw_ai::NoTools, &pw_ai::NoLog)
        .await
        .unwrap_err();
    assert!(matches!(err, AiError::Invalid(_)), "{err}");
    {
        let seen = seen.lock().unwrap();
        let repair = seen.bodies[1]["messages"].as_array().unwrap();
        assert_eq!(
            repair.len(),
            3,
            "the repair request appends; it never edits history"
        );
        assert!(
            repair[2]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("schema")
        );
    }
    let err = agent::run(&provider, model, &s, "x", &pw_ai::NoTools, &pw_ai::NoLog)
        .await
        .unwrap_err();
    assert_eq!(
        err,
        AiError::Refused {
            category: Some("general_harms".into())
        }
    );
    let run = agent::run(&provider, model, &s, "x", &pw_ai::NoTools, &pw_ai::NoLog)
        .await
        .unwrap();
    assert_eq!(run.output, json!({"drafts": []}));
    assert_eq!(run.usage.total(), 11_000, "keep actual provider usage");
}

#[tokio::test]
async fn truncated_grounded_output_gets_one_compact_retry_on_the_same_model() {
    let reply = |stop, text, searches| json!({"model": "test", "stop_reason": stop,
        "usage": {"input_tokens": 100, "output_tokens": 100, "server_tool_use": {"web_search_requests": searches}},
        "content": [{"type": "text", "text": text}]});
    let cut = reply("max_tokens", r#"{"drafts":["#, 3);
    let done = reply("end_turn", r#"{"drafts":[]}"#, 1);
    let (base, seen) = serve(vec![(200, cut), (200, done)]).await;
    let provider = ClaudeProvider::with_base("test-key", &base).unwrap().without_fallbacks();
    let mut model = models::pick(&provider.models().await.unwrap(), None).unwrap().clone();
    model.capabilities = json!({"server_tools": {"web_search": {"supported": true}}});
    let mut s = spec();
    s.tools.clear();
    s.web_search = Some(pw_ai::WebSearch { max_uses: 4 });
    let run = agent::run(&provider, &model, &s, "x", &pw_ai::NoTools, &pw_ai::NoLog).await.unwrap();
    assert_eq!(run.calls, 2);
    assert_eq!(run.usage.web_searches, 4);
    assert_eq!(run.answer_searches, 1);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.bodies[0]["model"], seen.bodies[1]["model"]);
    assert_eq!(seen.bodies[0]["tools"], seen.bodies[1]["tools"]);
    assert_eq!(seen.bodies[0]["messages"], seen.bodies[1]["messages"]);
    assert!(seen.bodies[1]["system"][0]["text"].as_str().unwrap().contains("Finish promptly"));
}

#[tokio::test]
async fn an_unfinished_turn_cannot_start_another_request_after_the_budget() {
    let paused = json!({"model": "m", "stop_reason": "pause_turn",
        "usage": usage(10_000, 20), "content": []});
    let (base, seen) = serve(vec![(200, paused)]).await;
    let provider = ClaudeProvider::with_base("test-key", &base).unwrap().without_fallbacks();
    let listed = provider.models().await.unwrap();
    let model = models::pick(&listed, None).unwrap();
    let error = agent::run(&provider, model, &spec(), "x", &pw_ai::NoTools, &pw_ai::NoLog)
        .await.unwrap_err();
    assert_eq!(error, AiError::Budget(10_000));
    assert_eq!(seen.lock().unwrap().bodies.len(), 1);
}

/// A searching agent: the search goes in as a server tool and no format is forced; a paused turn
/// goes back unchanged (no extra message); the cited prose answer is read for its JSON.
#[tokio::test]
async fn a_searching_agent_continues_a_paused_turn_and_reads_a_cited_answer() {
    let search = json!({"type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search", "input": {"query": "grid capex 2026"}});
    let results = json!({"type": "web_search_tool_result", "tool_use_id": "srvtoolu_1",
        "content": [{"type": "web_search_result", "url": "https://example.com", "title": "T", "encrypted_content": "enc", "page_age": "1 day"}]});
    let paused = json!({"model": "claude-opus-5-5", "stop_reason": "pause_turn",
        "usage": {"input_tokens": 100, "output_tokens": 10, "server_tool_use": {"web_search_requests": 2}},
        "content": [search.clone(), results.clone()]});
    let answer = json!({"drafts": [{"expression": "rank(close)", "rationale": "found"}]});
    let done = json!({"model": "claude-opus-5-5", "stop_reason": "end_turn",
    "usage": {"input_tokens": 150, "output_tokens": 40, "server_tool_use": {"web_search_requests": 1}},
    "content": [
        {"type": "text", "text": "From what I found, "},
        {"type": "text", "text": format!("here it is: {answer}"), "citations": [{"type": "web_search_result_location", "url": "https://example.com", "title": "T", "encrypted_index": "i", "cited_text": "c"}]}
    ]});
    let (base, seen) = serve(vec![(200, paused), (200, done)]).await;
    let provider = ClaudeProvider::with_base("test-key", &base).unwrap();
    let model = pw_ai::ModelInfo {
        id: "claude-opus-5-5".into(),
        display_name: "Opus".into(),
        created_at: None,
        max_input_tokens: None,
        max_tokens: None,
        capabilities: json!({"structured_outputs": {"supported": true}, "server_tools": {"web_search": {"supported": true}}}),
    };
    let mut s = spec();
    s.tools.clear();
    s.web_search = Some(pw_ai::WebSearch { max_uses: 8 });
    let run = agent::run(&provider, &model, &s, "research", &pw_ai::NoTools, &pw_ai::NoLog)
        .await
        .unwrap();
    assert_eq!(run.output, answer);
    assert_eq!(run.usage.web_searches, 3);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.bodies[0]["tools"][0]["type"], "web_search_20260318");
    assert!(
        seen.bodies[0]
            .get("output_config")
            .and_then(|o| o.get("format"))
            .is_none()
    );
    assert!(
        seen.bodies[0]["system"][0]["text"]
            .as_str()
            .unwrap()
            .contains("JSON schema")
    );
    // The continuation: the paused turn back exactly as it came, and nothing after it.
    let msgs = seen.bodies[1]["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[1]["role"], "assistant");
    assert_eq!(msgs[1]["content"], json!([search, results]));
}
