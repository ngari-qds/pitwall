//! A quick test of a provider and one of its models, for the settings screen: are the models
//! listed, does the model answer a tiny question in JSON, and how long each takes. It says plainly
//! what is wrong and what to try, so a slow or unfit model is found before the crew relies on it.

use std::time::Instant;

use serde::Serialize;
use serde_json::{Value, json};

use crate::provider::Provider;
use crate::types::{ChatRequest, Part, Turn};

/// What a test found.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    pub provider: String,
    pub local: bool,
    /// The model tested (chosen, or the one the crew would pick).
    pub model: Option<String>,
    pub models_listed: usize,
    pub list_ms: u64,
    pub answer_ms: Option<u64>,
    /// The model answered the question with the JSON asked for.
    pub ok: bool,
    /// The model declares structured outputs (answers are held to a schema).
    pub structured: bool,
    /// The start of what it answered.
    pub reply: String,
    pub error: Option<String>,
    /// What to try, when something is wrong or slow.
    pub hint: Option<String>,
    /// Models tried first that this key cannot use, each with why (the crew skips them too).
    pub skipped: Vec<String>,
}

/// How long a test waits for a hosted model's answer before saying so (a rate-limited free key
/// would otherwise keep the screen waiting through every retry).
const ANSWER_WAIT: std::time::Duration = std::time::Duration::from_secs(45);

/// Tests `provider` with `model` (or the model the crew would choose).
pub async fn probe(name: &str, provider: &dyn Provider, model: Option<&str>) -> Probe {
    let mut out = Probe {
        provider: name.to_string(),
        local: provider.is_local(),
        model: None,
        models_listed: 0,
        list_ms: 0,
        answer_ms: None,
        ok: false,
        structured: false,
        reply: String::new(),
        error: None,
        hint: None,
        skipped: Vec::new(),
    };
    let started = Instant::now();
    let listed = match provider.models().await {
        Ok(l) => l,
        Err(e) => {
            out.list_ms = started.elapsed().as_millis() as u64;
            out.hint = Some(if out.local {
                "Start the local runtime (ollama serve) and pull a model (ollama pull qwen2.5:7b), then test again.".into()
            } else {
                "Check the API key and the base URL; the provider must be reachable from this computer."
                    .into()
            });
            out.error = Some(e.to_string());
            return out;
        }
    };
    out.list_ms = started.elapsed().as_millis() as u64;
    out.models_listed = listed.len();
    let chosen = model
        .filter(|m| !m.trim().is_empty())
        .and_then(|id| listed.iter().find(|m| m.id == id));
    // Your model, or the ones Pitwall would use in order (moving on, as the crew does, past a
    // model this key cannot use).
    let candidates: Vec<&crate::types::ModelInfo> = match chosen {
        Some(m) => vec![m],
        None => crate::models::ranked(&listed).into_iter().take(4).collect(),
    };
    if candidates.is_empty() {
        out.error = Some("the provider lists no models".into());
        out.hint = Some(if out.local {
            "Pull a model first: ollama pull qwen2.5:7b (or any model that fits this computer's memory)."
                .into()
        } else {
            "This key may not have access to any model; check it on the provider's site.".into()
        });
        return out;
    }
    let schema = json!({
        "type": "object",
        "properties": {"ok": {"type": "boolean"}, "word": {"type": "string"}},
        "required": ["ok", "word"],
        "additionalProperties": false
    });
    let last = candidates.len() - 1;
    for (i, m) in candidates.into_iter().enumerate() {
        out.model = Some(m.id.clone());
        out.structured = m.structured_outputs();
        let request = ChatRequest {
            model: m.id.clone(),
            system: format!(
                "You are being tested. Answer with only a JSON object that follows this schema: {schema}"
            ),
            turns: vec![Turn::user("Set ok to true and word to \"alpha\".")],
            tools: Vec::new(),
            output_schema: Some(schema.clone()),
            max_tokens: 512,
            effort: None,
            thinking: false,
            web_search: None,
        };
        let asked = Instant::now();
        let answer = if out.local {
            provider.chat(&request, m).await
        } else {
            tokio::time::timeout(ANSWER_WAIT, provider.chat(&request, m))
                .await
                .unwrap_or_else(|_| {
                    Err(crate::provider::AiError::Unavailable(format!(
                        "no answer within {} s (the key may be rate-limited, or the model busy)",
                        ANSWER_WAIT.as_secs()
                    )))
                })
        };
        match answer {
            Ok(resp) => {
                let ms = asked.elapsed().as_millis() as u64;
                out.answer_ms = Some(ms);
                let text: String = resp
                    .parts
                    .iter()
                    .filter_map(|p| match p {
                        Part::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect();
                out.reply = text.chars().take(200).collect();
                let parsed: Option<Value> = crate::schema::parse_json(&text).ok();
                out.ok = parsed
                    .as_ref()
                    .is_some_and(|v| v.get("ok").and_then(Value::as_bool) == Some(true));
                out.hint = if !out.ok {
                    Some(
                        "The model did not answer with the JSON asked for: the crew would fall back to the rules. Pick a model with structured output support (for local models, a recent instruction-tuned one such as qwen2.5 or llama3.1)."
                            .into(),
                    )
                } else if out.local && ms > 60_000 {
                    Some(format!(
                        "It works, but a tiny answer took {}s: real requests are much longer. Pick a smaller model for this computer, or give only some roles to it (Settings → AI & crew → Roles).",
                        ms / 1000
                    ))
                } else if ms > 30_000 {
                    Some("It works, but slowly; the crew waits for each answer.".into())
                } else {
                    None
                };
                return out;
            }
            Err(e @ crate::provider::AiError::ModelUnavailable(_)) if i < last => {
                out.skipped.push(format!("{}: {e}", m.id));
            }
            Err(e) => {
                out.answer_ms = Some(asked.elapsed().as_millis() as u64);
                out.hint = Some(match &e {
                    _ if out.local => "The runtime answered the list but not the question: the model may be too big for this computer's memory. Try a smaller one.".into(),
                    crate::provider::AiError::Auth(_) => "The key was refused: paste it again (no spaces), and check on the provider's site that it is active and allowed this API.".into(),
                    crate::provider::AiError::ModelUnavailable(_) => "This key cannot use this model: pick another one above (a flash or mini model is often included in free keys), or enable billing on the provider's site.".into(),
                    crate::provider::AiError::RateLimited { .. } | crate::provider::AiError::Unavailable(_) => "The provider is busy or this key is rate-limited (free keys allow only a few requests a minute): test again in a minute, or pick a smaller model.".into(),
                    _ => "The provider refused the request: the model may not be available to this key, or the key's credit is used up.".into(),
                });
                out.error = Some(e.to_string());
                return out;
            }
        }
    }
    out
}
