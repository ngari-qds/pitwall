#![allow(clippy::unwrap_used, clippy::expect_used)]
//! A model that keeps calling tools: once its rounds are spent it is told to answer with what it
//! has, and it does; one that still calls tools after that fails with why.

use async_trait::async_trait;
use pw_ai::agent::{self, AgentSpec, ToolHost};
use pw_ai::schema::object;
use pw_ai::types::{ChatRequest, ChatResponse, ModelInfo, Part, Role, Stop, Usage};
use pw_ai::{AiError, Effort, NoLog, Provider, ToolSpec};
use serde_json::{Value, json};

/// Calls `lookup` every turn; answers once told it has no rounds left, unless `stubborn`.
struct Curious {
    stubborn: bool,
}

#[async_trait]
impl Provider for Curious {
    fn name(&self) -> &str {
        "fake"
    }
    fn is_local(&self) -> bool {
        false
    }
    async fn models(&self) -> Result<Vec<ModelInfo>, AiError> {
        Ok(Vec::new())
    }
    async fn chat(&self, r: &ChatRequest, _m: &ModelInfo) -> Result<ChatResponse, AiError> {
        let last = r.turns.last().unwrap();
        let told = last.role == Role::User
            && last
                .parts
                .iter()
                .any(|p| matches!(p, Part::Text { text } if text.contains("no tool rounds left")));
        let (parts, stop) = if told && !self.stubborn {
            (
                vec![Part::text(r#"{"answer": "from what I have"}"#)],
                Stop::EndTurn,
            )
        } else {
            let n = r.turns.len();
            (
                vec![Part::ToolCall {
                    id: format!("c{n}"),
                    name: "lookup".into(),
                    input: json!({"q": "more"}),
                }],
                Stop::ToolUse,
            )
        };
        Ok(ChatResponse {
            parts,
            raw: None,
            stop,
            usage: Usage::default(),
            model: "fake-1".into(),
        })
    }
}

struct Lookup;

#[async_trait]
impl ToolHost for Lookup {
    async fn call(&self, _name: &str, _input: &Value) -> Result<Value, String> {
        Ok(json!({"found": 1}))
    }
}

fn spec() -> AgentSpec {
    AgentSpec {
        role: "analyst".into(),
        prompt_version: 1,
        system: "Explain.".into(),
        output_schema: object(json!({"answer": {"type": "string"}})),
        tools: vec![ToolSpec {
            name: "lookup".into(),
            description: "look something up".into(),
            input_schema: object(json!({"q": {"type": "string"}})),
        }],
        max_tool_rounds: 3,
        max_tokens: 1_000,
        effort: Effort::Low,
        thinking: false,
        token_budget: 100_000,
        web_search: None,
    }
}

fn model() -> ModelInfo {
    ModelInfo {
        id: "fake-1".into(),
        display_name: "Fake".into(),
        created_at: None,
        max_input_tokens: None,
        max_tokens: None,
        capabilities: Value::Null,
    }
}

#[tokio::test]
async fn a_model_out_of_tool_rounds_answers_with_what_it_has() {
    let run = agent::run(
        &Curious { stubborn: false },
        &model(),
        &spec(),
        "why?",
        &Lookup,
        &NoLog,
    )
    .await
    .unwrap();
    assert_eq!(run.output["answer"], "from what I have");
    assert_eq!(run.tool_calls, 3, "three rounds, then the answer");

    let err = agent::run(
        &Curious { stubborn: true },
        &model(),
        &spec(),
        "why?",
        &Lookup,
        &NoLog,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("more than 3 tool rounds"), "{err}");
}
