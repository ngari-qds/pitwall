#![allow(clippy::unwrap_used, clippy::expect_used)]
//! An OpenAI-compatible service against a local stand-in: model listing (non-chat models left out),
//! a tool round trip through the agent runner with the service's own assistant message echoed back,
//! and a service that refuses `json_schema` getting the schema in the prompt instead.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use pw_ai::agent::{self, AgentSpec, ToolHost};
use pw_ai::registry::{ProviderConfig, preset_by_id};
use pw_ai::schema::object;
use pw_ai::{Effort, NoLog, Provider, ToolSpec};
use serde_json::{Value, json};

#[derive(Default)]
struct Seen {
    bodies: Vec<Value>,
    script: Vec<(u16, Value)>,
}

type Shared = Arc<Mutex<Seen>>;

async fn models(headers: HeaderMap) -> Response {
    assert_eq!(headers.get("authorization").unwrap(), "Bearer sk-test");
    axum::Json(json!({"object": "list", "data": [
        {"id": "chat-large", "created": 1_760_000_000, "owned_by": "x"},
        {"id": "text-embedding-small", "created": 1_700_000_000, "owned_by": "x"},
        {"id": "models/chat-small", "created": 1_750_000_000, "owned_by": "x"}
    ]}))
    .into_response()
}

async fn chat(State(s): State<Shared>, axum::Json(body): axum::Json<Value>) -> Response {
    let mut s = s.lock().unwrap();
    s.bodies.push(body);
    let (status, answer) = s.script.remove(0);
    (StatusCode::from_u16(status).unwrap(), axum::Json(answer)).into_response()
}

async fn serve(script: Vec<(u16, Value)>) -> (String, Shared) {
    let state: Shared = Arc::new(Mutex::new(Seen {
        script,
        ..Seen::default()
    }));
    let app = Router::new()
        .route("/v1/models", get(models))
        .route("/v1/chat/completions", post(chat))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/v1/"), state)
}

/// A service at a non-loopback name would need a key; the stand-in runs on 127.0.0.1, so the test
/// passes the key explicitly and checks it arrives.
fn provider(base: &str, json_schema: bool) -> Arc<dyn Provider> {
    ProviderConfig {
        id: "openai".into(),
        preset: "openai".into(),
        base_url: Some(base.into()),
        json_schema: Some(json_schema),
        local: Some(false),
        enabled: true,
        ..ProviderConfig::default()
    }
    .connect(Some("sk-test".into()))
    .unwrap()
}

struct Tools;

#[async_trait]
impl ToolHost for Tools {
    async fn call(&self, name: &str, input: &Value) -> Result<Value, String> {
        assert_eq!(name, "check_expression");
        Ok(json!({"simulatable": true, "expression": input["expression"]}))
    }
}

fn spec() -> AgentSpec {
    AgentSpec {
        role: "engineer".into(),
        prompt_version: 1,
        system: "You write expressions.".into(),
        output_schema: object(json!({"expression": {"type": "string"}})),
        tools: vec![ToolSpec {
            name: "check_expression".into(),
            description: "compile".into(),
            input_schema: object(json!({"expression": {"type": "string"}})),
        }],
        max_tool_rounds: 3,
        max_tokens: 1_000,
        effort: Effort::Medium,
        thinking: false,
        token_budget: 100_000,
        web_search: None,
    }
}

#[tokio::test]
async fn lists_chat_models_and_runs_a_tool_round_trip() {
    let (base, seen) = serve(vec![
        (
            200,
            json!({"model": "chat-large", "choices": [{"finish_reason": "tool_calls", "message": {
                "role": "assistant", "content": null,
                "tool_calls": [{"id": "call_1", "type": "function",
                    "function": {"name": "check_expression", "arguments": "{\"expression\":\"rank(close)\"}"}}]
            }}], "usage": {"prompt_tokens": 50, "completion_tokens": 10}}),
        ),
        (
            200,
            json!({"model": "chat-large", "choices": [{"finish_reason": "stop", "message": {
                "role": "assistant", "content": "{\"expression\": \"rank(close)\"}"
            }}], "usage": {"prompt_tokens": 80, "completion_tokens": 12}}),
        ),
    ])
    .await;
    let p = provider(&base, true);
    let listed = p.models().await.unwrap();
    let ids: Vec<&str> = listed.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        ["chat-large", "chat-small"],
        "embeddings left out, prefixes dropped"
    );
    assert_eq!(listed[0].created_at.as_deref(), Some("2025-10-09T08:53:20Z"));
    assert!(listed[0].structured_outputs());

    let run = agent::run(p.as_ref(), &listed[0], &spec(), "write one", &Tools, &NoLog)
        .await
        .unwrap();
    assert_eq!(run.output["expression"], "rank(close)");
    assert_eq!((run.calls, run.tool_calls, run.usage.total()), (2, 1, 152));
    let bodies = seen.lock().unwrap().bodies.clone();
    assert_eq!(bodies[0]["response_format"]["json_schema"]["strict"], true);
    assert_eq!(bodies[0]["max_completion_tokens"], 1_000);
    // Second request: the assistant's tool call as the service sent it, then the tool's result.
    let msgs = bodies[1]["messages"].as_array().unwrap();
    assert_eq!(msgs[2]["tool_calls"][0]["id"], "call_1");
    assert_eq!(msgs[3]["role"], "tool");
    assert_eq!(msgs[3]["tool_call_id"], "call_1");
}

#[tokio::test]
async fn a_service_that_refuses_json_schema_gets_the_schema_in_the_prompt() {
    let (base, seen) = serve(vec![
        (400, json!({"error": {"message": "response_format json_schema is not supported"}})),
        (
            200,
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "```json\n{\"expression\": \"zscore(volume)\"}\n```"}}]}),
        ),
    ])
    .await;
    let p = provider(&base, true);
    let model = p.models().await.unwrap().remove(0);
    let mut s = spec();
    s.tools.clear();
    let run = agent::run(p.as_ref(), &model, &s, "write one", &pw_ai::NoTools, &NoLog)
        .await
        .unwrap();
    assert_eq!(run.output["expression"], "zscore(volume)");
    let bodies = seen.lock().unwrap().bodies.clone();
    assert!(bodies[0].get("response_format").is_some());
    assert!(bodies[1].get("response_format").is_none());
    assert!(
        bodies[1]["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("JSON schema")
    );
    assert!(preset_by_id("gemini").is_some());
}

/// NVIDIA's gateway answers a `json_schema` request for some models with 502 after half a
/// minute: one try, then the schema in the prompt, for this request and the model's next ones.
#[tokio::test]
async fn a_gateway_that_cannot_serve_json_schema_gets_the_schema_in_the_prompt_at_once() {
    let ok = |e: &str| {
        (
            200,
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": format!("{{\"expression\": \"{e}\"}}")}}]}),
        )
    };
    let (base, seen) = serve(vec![
        (502, json!({"error": {"message": "Bad Gateway"}})),
        ok("zscore(volume)"),
        ok("rank(volume)"),
    ])
    .await;
    let p = provider(&base, true);
    let model = p.models().await.unwrap().remove(0);
    let mut s = spec();
    s.tools.clear();
    let run = agent::run(p.as_ref(), &model, &s, "write one", &pw_ai::NoTools, &NoLog)
        .await
        .unwrap();
    assert_eq!(run.output["expression"], "zscore(volume)");
    let again = agent::run(p.as_ref(), &model, &s, "write another", &pw_ai::NoTools, &NoLog)
        .await
        .unwrap();
    assert_eq!(again.output["expression"], "rank(volume)");
    let bodies = seen.lock().unwrap().bodies.clone();
    assert_eq!(bodies.len(), 3, "the 502 was not retried as it was");
    assert!(bodies[0].get("response_format").is_some());
    assert!(bodies[1].get("response_format").is_none());
    assert!(
        bodies[2].get("response_format").is_none(),
        "remembered for the model"
    );
}

#[tokio::test]
async fn a_rate_limited_service_is_waited_for_and_tried_again() {
    let (base, seen) = serve(vec![
        (429, json!({"error": {"message": "Rate limit exceeded: free-models-per-min"}})),
        (
            200,
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "{\"expression\": \"rank(volume)\"}"}}]}),
        ),
    ])
    .await;
    let p = provider(&base, true);
    let model = p.models().await.unwrap().remove(0);
    let mut s = spec();
    s.tools.clear();
    let started = std::time::Instant::now();
    let run = agent::run(p.as_ref(), &model, &s, "write one", &pw_ai::NoTools, &NoLog)
        .await
        .unwrap();
    assert_eq!(run.output["expression"], "rank(volume)");
    assert_eq!(seen.lock().unwrap().bodies.len(), 2, "asked again after the 429");
    assert!(
        started.elapsed() >= std::time::Duration::from_secs(1),
        "it waited first"
    );
}

// ── Gemini ──────────────────────────────────────────────────────────────────────────────────────

#[derive(Default)]
struct Gemini {
    listed: usize,
    bodies: Vec<Value>,
}

type GeminiState = Arc<Mutex<Gemini>>;

/// Gemini's own model list: chat models and others (video, images, embeddings, speech, live audio).
async fn gemini_models(State(s): State<GeminiState>, headers: HeaderMap) -> Response {
    if headers.get("x-goog-api-key").and_then(|v| v.to_str().ok()) != Some("gm-test") {
        // Gemini answers a wrong key with 400, and its OpenAI-compatible errors come in an array.
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!([{"error": {"code": 400, "message": "API key not valid. Please pass a valid API key.", "status": "INVALID_ARGUMENT"}}])),
        )
            .into_response();
    }
    s.lock().unwrap().listed += 1;
    let m = |name: &str, methods: &[&str], out: u64| {
        json!({"name": format!("models/{name}"), "displayName": name, "inputTokenLimit": 1_048_576,
               "outputTokenLimit": out, "supportedGenerationMethods": methods})
    };
    let chat = ["generateContent", "countTokens"];
    axum::Json(json!({"models": [
        m("gemini-2.5-pro", &chat, 65_536),
        m("gemini-2.5-flash", &chat, 65_536),
        m("gemini-3-pro-preview", &chat, 65_536),
        m("gemma-3-27b-it", &chat, 8_192),
        m("gemini-2.5-flash-preview-tts", &chat, 16_384),
        m("veo-3.0-generate-preview", &["predictLongRunning"], 0),
        m("imagen-4.0-generate-001", &["predict"], 0),
        m("gemini-embedding-001", &["embedContent"], 1),
        m("gemini-live-2.5-flash", &["bidiGenerateContent"], 8_192),
    ]}))
    .into_response()
}

async fn gemini_chat(State(s): State<GeminiState>, axum::Json(body): axum::Json<Value>) -> Response {
    s.lock().unwrap().bodies.push(body.clone());
    let model = body["model"].as_str().unwrap_or_default().to_string();
    let refuse = |status: StatusCode, message: String| {
        (
            status,
            axum::Json(json!([{"error": {"code": status.as_u16(), "message": message}}])),
        )
            .into_response()
    };
    if model == "gemini-2.5-pro" {
        return refuse(
            StatusCode::TOO_MANY_REQUESTS,
            "Quota exceeded for metric: generativelanguage.googleapis.com/generate_content_free_tier_requests, limit: 0, model: gemini-2.5-pro".into(),
        );
    }
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    if model.starts_with("gemma") {
        if body.get("response_format").is_some() {
            return refuse(
                StatusCode::BAD_REQUEST,
                format!("JSON mode is not enabled for models/{model}"),
            );
        }
        if messages.iter().any(|m| m["role"] == "system") {
            return refuse(
                StatusCode::BAD_REQUEST,
                format!("Developer instruction is not enabled for models/{model}"),
            );
        }
    }
    axum::Json(
        json!({"model": model, "choices": [{"finish_reason": "stop", "message": {
        "role": "assistant", "content": "{\"ok\": true, \"word\": \"alpha\"}"
    }}], "usage": {"prompt_tokens": 20, "completion_tokens": 8}}),
    )
    .into_response()
}

#[tokio::test]
async fn gemini_lists_only_chat_models_and_moves_past_one_the_key_cannot_use() {
    let state: GeminiState = Arc::default();
    let app = Router::new()
        .route("/v1beta/models", get(gemini_models))
        .route("/v1beta/openai/chat/completions", post(gemini_chat))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let gemini = |key: &str| {
        ProviderConfig {
            id: "gemini".into(),
            preset: "gemini".into(),
            base_url: Some(format!("http://{addr}/v1beta/openai/")),
            local: Some(false),
            enabled: true,
            ..ProviderConfig::default()
        }
        .connect(Some(key.into()))
        .unwrap()
    };

    let p = gemini("gm-test");
    let listed = p.models().await.unwrap();
    let ids: Vec<&str> = listed.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "gemini-2.5-flash",
            "gemini-2.5-pro",
            "gemini-3-pro-preview",
            "gemma-3-27b-it"
        ],
        "video, images, embeddings, speech and live audio left out"
    );
    assert_eq!(listed[1].max_tokens, Some(65_536));
    // Remembered: the settings screen and the crew do not ask again.
    p.models().await.unwrap();
    assert_eq!(state.lock().unwrap().listed, 1);
    // No dates: the larger output, a stable release, then the larger size.
    let order: Vec<&str> = pw_ai::models::ranked(&listed)
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(
        order,
        [
            "gemini-2.5-pro",
            "gemini-2.5-flash",
            "gemini-3-pro-preview",
            "gemma-3-27b-it"
        ]
    );

    // The test moves past the model this key has no quota for, as the crew does.
    let probe = pw_ai::probe("gemini", p.as_ref(), None).await;
    assert!(probe.ok, "{probe:?}");
    assert_eq!(probe.model.as_deref(), Some("gemini-2.5-flash"));
    assert_eq!(probe.skipped.len(), 1);
    assert!(
        probe.skipped[0].contains("quota on this key is zero"),
        "{}",
        probe.skipped[0]
    );

    // Gemma takes neither JSON mode nor a system message: both are moved into the prompt.
    let probe = pw_ai::probe("gemini", p.as_ref(), Some("gemma-3-27b-it")).await;
    assert!(probe.ok, "{probe:?}");
    let last = state.lock().unwrap().bodies.last().cloned().unwrap();
    assert!(last.get("response_format").is_none());
    let messages = last["messages"].as_array().unwrap();
    assert!(messages.iter().all(|m| m["role"] != "system"));
    assert!(
        messages[0]["content"]
            .as_str()
            .unwrap()
            .starts_with("You are being tested")
    );

    // A wrong key says so, in Gemini's words, at once.
    let err = gemini("wrong").models().await.unwrap_err();
    assert!(
        matches!(err, pw_ai::AiError::Auth(ref m) if m.contains("API key not valid")),
        "{err}"
    );
}
