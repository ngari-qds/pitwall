//! `pitwall probe`: read-only API discovery for the Phase 0 spike.
//!
//! Makes a dozen GET and OPTIONS requests and records what the API looks like: status codes, which
//! rate-limit and caching headers appear, and the *shape* of each JSON body (field names and types).
//! Values are not recorded, except counts, record-set column names, check names and permission names.
//! The report contains no token, no email, no alpha code and no alpha IDs, so it can be shared.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use pw_brain::{ProbeMethod, ProbeResponse};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::{Ctx, Env, Outcome, failure, signed_in};

/// Record sets worth knowing about for Phase 2 (the names BRAIN and ACE use).
const RECORD_SETS: &[&str] = &[
    "pnl",
    "daily-pnl",
    "yearly-stats",
    "turnover",
    "sharpe",
    "returns",
    "drawdown",
];
/// Never wait longer than this for a record set that is still being computed.
const MAX_WAIT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    question: &'static str,
    request: String,
    status: Option<u16>,
    /// Rate-limit, caching and retry headers, with values.
    headers: BTreeMap<String, String>,
    /// Field names and types of the body, values removed.
    #[serde(skip_serializing_if = "Value::is_null")]
    shape: Value,
    /// Small non-identifying facts (counts, column names, check names).
    #[serde(skip_serializing_if = "Map::is_empty")]
    facts: Map<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Field names and JSON types, recursively; arrays become their length plus the first item's shape.
pub(crate) fn shape(v: &Value, depth: usize) -> Value {
    if depth == 0 {
        return json!("…");
    }
    match v {
        Value::Object(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), shape(v, depth - 1))).collect()),
        Value::Array(a) => {
            json!({ "array": a.len(), "item": a.first().map_or(Value::Null, |x| shape(x, depth - 1)) })
        }
        Value::String(_) => json!("string"),
        Value::Number(_) => json!("number"),
        Value::Bool(_) => json!("bool"),
        Value::Null => json!("null"),
    }
}

fn interesting_headers(r: &ProbeResponse) -> BTreeMap<String, String> {
    r.headers
        .iter()
        .filter(|(k, _)| {
            k.starts_with("x-ratelimit")
                || matches!(
                    k.as_str(),
                    "retry-after" | "etag" | "last-modified" | "cache-control" | "allow"
                )
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

async fn ask(
    ctx: &Ctx,
    question: &'static str,
    template: &'static str,
    method: ProbeMethod,
    path: String,
    accept_v4: bool,
    extra: Vec<(&'static str, String)>,
) -> (Step, Option<ProbeResponse>) {
    ctx.governor.pace().await;
    let shown = template.to_string();
    let result = ctx
        .session
        .run(|c| {
            let path = path.clone();
            let extra = extra.clone();
            async move {
                let headers: Vec<(&str, &str)> = extra.iter().map(|(k, v)| (*k, v.as_str())).collect();
                c.probe(template, method, &path, accept_v4, &headers).await
            }
        })
        .await;
    match result {
        Ok(r) => (
            Step {
                question,
                request: format!(
                    "{} {shown}",
                    if method == ProbeMethod::Get {
                        "GET"
                    } else {
                        "OPTIONS"
                    }
                ),
                status: Some(r.status),
                headers: interesting_headers(&r),
                shape: r.body.as_ref().map_or(Value::Null, |b| shape(b, 6)),
                facts: Map::new(),
                error: None,
            },
            Some(r),
        ),
        Err(e) => (
            Step {
                question,
                request: shown,
                status: None,
                headers: BTreeMap::new(),
                shape: Value::Null,
                facts: Map::new(),
                error: Some(e.to_string()),
            },
            None,
        ),
    }
}

/// Repeats a GET while BRAIN answers with `Retry-After` (results still being computed).
async fn ask_until_ready(
    ctx: &Ctx,
    question: &'static str,
    template: &'static str,
    path: String,
) -> (Step, Option<ProbeResponse>) {
    let mut waited = Duration::ZERO;
    loop {
        let (mut step, r) = ask(
            ctx,
            question,
            template,
            ProbeMethod::Get,
            path.clone(),
            false,
            vec![],
        )
        .await;
        let wait = r
            .as_ref()
            .and_then(|r| r.headers.get("retry-after"))
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|s| *s > 0.0)
            .map(Duration::from_secs_f64);
        match wait {
            Some(w) if waited + w <= MAX_WAIT => {
                waited += w;
                tokio::time::sleep(w).await;
            }
            _ => {
                if waited > Duration::ZERO {
                    step.facts
                        .insert("waitedSeconds".into(), json!(waited.as_secs_f64()));
                }
                return (step, r);
            }
        }
    }
}

pub async fn probe(env: &Env, out: Option<&PathBuf>) -> Result<Outcome, Outcome> {
    let ctx = signed_in(env).await?;
    let mut steps = Vec::new();

    let (mut s, r) = ask(
        &ctx,
        "Session shape and token lifetime",
        "/authentication",
        ProbeMethod::Get,
        "/authentication".into(),
        false,
        vec![],
    )
    .await;
    if let Some(body) = r.and_then(|r| r.body) {
        if let Some(exp) = body.pointer("/token/expiry") {
            s.facts.insert("tokenExpirySeconds".into(), exp.clone());
        }
        if let Some(p) = body.get("permissions") {
            s.facts.insert("permissions".into(), p.clone());
        }
    }
    steps.push(s);

    let (mut s, r) = ask(
        &ctx,
        "Listing your alphas: count and row shape (Q3)",
        "/users/self/alphas",
        ProbeMethod::Get,
        "/users/self/alphas?limit=1&offset=0&hidden=false&order=-dateCreated".into(),
        true,
        vec![],
    )
    .await;
    let body = r.and_then(|r| r.body);
    let alpha_id = body
        .as_ref()
        .and_then(|b| b.pointer("/results/0/id"))
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(count) = body.as_ref().and_then(|b| b.get("count")) {
        s.facts.insert("count".into(), count.clone());
    }
    steps.push(s);

    let (s, _) = ask(
        &ctx,
        "Listing past the offset ceiling (Q3)",
        "/users/self/alphas",
        ProbeMethod::Get,
        "/users/self/alphas?limit=1&offset=1000&hidden=false&order=-dateCreated".into(),
        true,
        vec![],
    )
    .await;
    steps.push(s);

    if let Some(id) = alpha_id {
        let (mut s, r) = ask(
            &ctx,
            "Alpha detail: is OS data included? (Q6)",
            "/alphas/{id}",
            ProbeMethod::Get,
            format!("/alphas/{id}"),
            false,
            vec![],
        )
        .await;
        if let Some(b) = r.and_then(|r| r.body) {
            s.facts
                .insert("hasOs".into(), json!(b.get("os").is_some_and(|v| !v.is_null())));
            s.facts.insert(
                "topLevelFields".into(),
                json!(b.as_object().map(|m| m.keys().collect::<Vec<_>>())),
            );
        }
        steps.push(s);

        let (s, _) = ask(
            &ctx,
            "Record-set index for an alpha",
            "/alphas/{id}/recordsets",
            ProbeMethod::Get,
            format!("/alphas/{id}/recordsets"),
            false,
            vec![],
        )
        .await;
        steps.push(s);

        for name in RECORD_SETS {
            let (mut s, r) = ask_until_ready(
                &ctx,
                "Record set availability and columns (Phase 2.2)",
                "/alphas/{id}/recordsets/{name}",
                format!("/alphas/{id}/recordsets/{name}"),
            )
            .await;
            s.request = format!("GET /alphas/{{id}}/recordsets/{name}");
            if let Some(b) = r.and_then(|r| r.body) {
                if let Some(props) = b.pointer("/schema/properties").and_then(Value::as_array) {
                    let cols: Vec<Value> = props
                        .iter()
                        .map(|p| json!({ "name": p.get("name"), "type": p.get("type") }))
                        .collect();
                    s.facts.insert("columns".into(), json!(cols));
                }
                if let Some(rows) = b.get("records").and_then(Value::as_array) {
                    s.facts.insert("rows".into(), json!(rows.len()));
                }
            }
            s.shape = Value::Null; // the columns above say it all, without values
            steps.push(s);
        }

        let (mut s, r) = ask_until_ready(
            &ctx,
            "Submission check shape",
            "/alphas/{id}/check",
            format!("/alphas/{id}/check"),
        )
        .await;
        if let Some(b) = r.and_then(|r| r.body) {
            let names: Vec<Value> = b
                .pointer("/is/checks")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|c| c.get("name").cloned()).collect())
                .unwrap_or_default();
            s.facts.insert("checkNames".into(), json!(names));
        }
        steps.push(s);
    } else {
        log_none(&mut steps);
    }

    let (s, _) = ask(
        &ctx,
        "Simulation settings and their field names (Q5)",
        "/simulations",
        ProbeMethod::Options,
        "/simulations".into(),
        false,
        vec![],
    )
    .await;
    steps.push(s);

    let scope = "instrumentType=EQUITY&region=USA&delay=1&universe=TOP3000";
    let (mut s, r) = ask(
        &ctx,
        "Datasets for USA·1·TOP3000",
        "/data-sets",
        ProbeMethod::Get,
        format!("/data-sets?{scope}&limit=1"),
        false,
        vec![],
    )
    .await;
    if let Some(c) = r.and_then(|r| r.body).and_then(|b| b.get("count").cloned()) {
        s.facts.insert("count".into(), c);
    }
    steps.push(s);

    let (mut s, r) = ask(
        &ctx,
        "Data fields filtered by dataset, page 2 (Q4)",
        "/data-fields",
        ProbeMethod::Get,
        format!("/data-fields?{scope}&dataset.id=pv1&limit=50&offset=50"),
        false,
        vec![],
    )
    .await;
    if let Some(b) = r.and_then(|r| r.body) {
        s.facts
            .insert("count".into(), b.get("count").cloned().unwrap_or(Value::Null));
        s.facts.insert(
            "resultsOnPage".into(),
            json!(b.get("results").and_then(Value::as_array).map(Vec::len)),
        );
    }
    steps.push(s);

    let (mut s, r) = ask(
        &ctx,
        "Operators: ETag support (Q8)",
        "/operators",
        ProbeMethod::Get,
        "/operators".into(),
        false,
        vec![],
    )
    .await;
    let etag = r.as_ref().and_then(|r| r.headers.get("etag").cloned());
    if let Some(b) = r.and_then(|r| r.body) {
        s.facts
            .insert("operators".into(), json!(b.as_array().map(Vec::len)));
    }
    s.shape = Value::Null;
    steps.push(s);
    if let Some(tag) = etag {
        let (mut s, _) = ask(
            &ctx,
            "Operators: does If-None-Match return 304? (Q8)",
            "/operators",
            ProbeMethod::Get,
            "/operators".into(),
            false,
            vec![("If-None-Match", tag)],
        )
        .await;
        s.shape = Value::Null;
        steps.push(s);
    }
    ctx.flush_calls();

    // Which endpoints carried which rate-limit headers (Q7).
    let mut rate: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for s in &steps {
        for h in s.headers.keys().filter(|h| h.starts_with("x-ratelimit")) {
            rate.entry(s.request.clone()).or_default().push(h.clone());
        }
    }
    let report = json!({
        "pitwall": env!("CARGO_PKG_VERSION"),
        "generatedAt": pw_store::now_ms(),
        "baseUrl": env.brain_url,
        "note": "Read-only: no simulations were run and nothing was changed. Values are removed except counts, column names, check names and permission names.",
        "rateLimitHeadersByEndpoint": rate,
        "steps": steps,
    });

    let path = out.cloned().unwrap_or_else(|| env.home.join("probe-report.json"));
    let text = serde_json::to_string_pretty(&report).map_err(|e| failure(e.into()))?;
    std::fs::write(&path, &text).map_err(|e| failure(anyhow::anyhow!("{}: {e}", path.display())))?;

    let ok = steps.iter().filter(|s| s.status.is_some_and(|c| c < 400)).count();
    let human = format!(
        "Probed {} requests ({} answered without an error). No simulations were run.\n\
         Report: {}\n\
         It holds status codes, header names and field names only: share it to settle the open API questions.",
        steps.len(),
        ok,
        path.display()
    );
    Ok(Outcome::ok(human, report))
}

fn log_none(steps: &mut Vec<Step>) {
    steps.push(Step {
        question: "Alpha detail, record sets and checks",
        request: "skipped".into(),
        status: None,
        headers: BTreeMap::new(),
        shape: Value::Null,
        facts: Map::new(),
        error: Some("this account has no alphas yet".into()),
    });
}
