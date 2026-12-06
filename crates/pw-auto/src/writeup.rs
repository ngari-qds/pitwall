//! The write-up of a passing alpha: rewrite it with named steps under a HYPOTHESIS / IMPLEMENTATION
//! comment, describe it (Idea, Rationale for data used, Rationale for operators used), re-simulate the
//! rewritten code, prove it is the same alpha, then write the name and description on BRAIN. The
//! submission check (where BRAIN computes correlations) and submitting stay your clicks.
//!
//! Accuracy does not rest on the AI. Pitwall splits the expression into steps itself
//! ([`pw_fx::steps`]); the AI only names the steps and writes the text, from the operators' and
//! fields' own descriptions. Before anything is simulated the draft is checked: the rewritten code
//! must be the original alpha (same canonical hash), every operator and field must be explained,
//! nothing the alpha does not use may be mentioned, and every number quoted must be in the
//! expression or its settings. After the simulation the rewritten alpha's numbers must match the
//! original's, or nothing is written on BRAIN.

use std::collections::{BTreeMap, BTreeSet};

use pw_brain::{Settings, SimulationKind};
use pw_fx::Catalog;
use pw_fx::ast::{ExprKind, StmtKind};
use pw_fx::steps::{self, Split, display_key};
use pw_governor::Governor;
use pw_session::SessionManager;
use pw_store::Store;
use pw_store::alphas::Metrics;
use pw_store::catalog::DescribedField;
use pw_store::ledger::{Origin, TrialKind};
use pw_store::writeups::WriteupRow;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::properties::{PropertyEdit, edit_properties};
use crate::race::{ManualRequest, TrialLink, queue_linked};

/// More steps than this are too many to name and read; such an alpha is left as it is.
pub const MAX_STEPS: usize = 24;
/// What BRAIN's description should at least have (the checklist warns below it).
pub const MIN_DESCRIPTION: usize = 100;
const MAX_HYPOTHESIS: usize = 450;
const MAX_IMPLEMENTATION: usize = 700;
const MAX_IDEA: usize = 450;
const MAX_DATA: usize = 900;
const MAX_OPERATORS: usize = 1200;

/// What you (or the AI) write: a name per step, the alpha's title and the five texts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Draft {
    /// Step placeholder (as [`pw_fx::steps::Step::key`]) → its name.
    pub names: BTreeMap<String, String>,
    /// CamelCase; the alpha's name is `<REGION>_D<delay>_<title>`.
    pub title: String,
    pub hypothesis: String,
    pub implementation: String,
    pub idea: String,
    pub data_rationale: String,
    pub operator_rationale: String,
}

/// One step as shown: its placeholder, the operator, and its code with earlier steps named.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepView {
    pub key: String,
    /// `step1`, `step2`…
    pub label: String,
    pub operator: String,
    pub code: String,
    pub full: String,
}

/// One metric of the original and the rewritten alpha.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricPair {
    pub metric: String,
    pub original: Option<f64>,
    pub rewritten: Option<f64>,
    pub same: bool,
}

/// Everything the write-up panel shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteupView {
    pub alpha_id: String,
    /// `none` (not started), `drafted`, `queued`, `failed`, `mismatch`, `described` or `ready`.
    pub state: String,
    pub draft: Draft,
    pub from_ai: bool,
    pub note: Option<String>,
    pub steps: Vec<StepView>,
    /// The last line with steps as `stepN`.
    pub result_line: String,
    pub expression: String,
    /// What must be fixed before the rewrite can be simulated (empty: ready).
    pub problems: Vec<String>,
    /// The rewritten code (the queued one once queued, else the draft's preview).
    pub code: Option<String>,
    /// `<REGION>_D<delay>_`.
    pub name_prefix: String,
    pub name: String,
    pub description: String,
    pub trial_id: Option<String>,
    pub new_alpha_id: Option<String>,
    pub comparison: Vec<MetricPair>,
    /// What happened at the last step, in words.
    pub message: Option<String>,
}

/// What a write-up is made from.
struct Context {
    expression: String,
    settings: Settings,
    split: Split,
    /// Data fields (groups aside) in order of appearance.
    fields: Vec<String>,
    /// Every operator called.
    operators: Vec<String>,
    /// Every identifier in the expression (fields, groups, variables) and every operator.
    idents: BTreeSet<String>,
    /// Numbers that may be quoted: literals, digits inside identifiers, and settings.
    numbers: Vec<f64>,
    described: Vec<DescribedField>,
}

fn context(store: &Store, catalog: &dyn Catalog, alpha_id: &str) -> Result<Context, String> {
    let a = store
        .alpha(alpha_id)
        .map_err(|e| format!("alpha {alpha_id}: {e}"))?;
    if a.kind == Some(SimulationKind::Super) {
        return Err(
            "a SuperAlpha has no single expression to rewrite; write its description on BRAIN".into(),
        );
    }
    let expression = a
        .regular
        .as_ref()
        .and_then(|c| c.code.clone())
        .filter(|c| !c.trim().is_empty())
        .ok_or_else(|| format!("alpha {alpha_id} has no expression in the warehouse; fetch it first"))?;
    let settings = a
        .settings
        .clone()
        .ok_or_else(|| format!("alpha {alpha_id} has no settings in the warehouse; fetch it first"))?;
    if settings.language.eq_ignore_ascii_case("PYTHON") {
        return Err("a Python alpha is not a Fast Expression; this rewrite is for Fast Expressions".into());
    }
    let split = steps::split(&expression).ok_or("the expression does not parse")?;
    if split.steps.len() > MAX_STEPS {
        return Err(format!(
            "{} operator calls are too many to name one by one (at most {MAX_STEPS})",
            split.steps.len()
        ));
    }
    let report = pw_fx::check(&expression, catalog, &pw_fx::CheckOptions::default());
    let (fields, operators) = report
        .analysis
        .as_ref()
        .map(|an| {
            (
                an.fields
                    .iter()
                    .filter(|f| {
                        f.kind != pw_fx::FieldKind::Group && pw_fx::catalog::common_group(&f.name).is_none()
                    })
                    .map(|f| f.name.clone())
                    .collect::<Vec<_>>(),
                an.calls.keys().cloned().collect::<Vec<_>>(),
            )
        })
        .unwrap_or_default();
    let mut idents = BTreeSet::new();
    let mut numbers = vec![
        0.0,
        1.0,
        f64::from(settings.delay),
        f64::from(settings.decay),
        settings.truncation,
    ];
    let parsed = pw_fx::parse(&expression);
    for stmt in &parsed.program.stmts {
        let (StmtKind::Assign { value, .. } | StmtKind::Expr(value)) = &stmt.kind else {
            continue;
        };
        value.walk(&mut |e| match &e.kind {
            ExprKind::Ident(n) => {
                idents.insert(n.clone());
            }
            ExprKind::Call { callee, .. } => {
                idents.insert(callee.name.clone());
            }
            ExprKind::Number { value, .. } => numbers.push(*value),
            _ => {}
        });
    }
    for id in idents.iter() {
        for run in id.split(|c: char| !c.is_ascii_digit()).filter(|r| !r.is_empty()) {
            if let Ok(n) = run.parse::<f64>() {
                numbers.push(n);
            }
        }
    }
    let described = store.fields_described(&fields).map_err(|e| e.to_string())?;
    Ok(Context {
        expression,
        settings,
        split,
        fields,
        operators,
        idents,
        numbers,
        described,
    })
}

/// A step's code (or the last line) with placeholders shown as `stepN`.
fn shown(code: &str, split: &Split) -> String {
    let mut out = code.to_string();
    // Longest keys first, so `step1` never replaces part of `step12`.
    let mut keys: Vec<&str> = split.steps.iter().map(|s| s.key.as_str()).collect();
    keys.sort_by_key(|k| std::cmp::Reverse(k.len()));
    for k in keys {
        out = out.replace(k, &display_key(k));
    }
    out
}

fn name_prefix(settings: &Settings) -> String {
    format!(
        "{}_D{}_",
        settings.region.trim().to_ascii_uppercase(),
        settings.delay
    )
}

/// The facts sent to the AI.
fn facts(ctx: &Context, store: &Store) -> Value {
    let reference = crate::opref::reference();
    let operators: Vec<Value> = ctx
        .operators
        .iter()
        .map(|name| {
            let r = reference.get(name);
            json!({
                "name": name,
                "definition": r.map(|o| o.definition.clone()),
                "description": r.map(|o| o.description.clone()),
                "category": r.map(|o| o.category.clone()),
            })
        })
        .collect();
    let types = store.field_types(&ctx.fields).unwrap_or_default();
    let fields: Vec<Value> = ctx
        .fields
        .iter()
        .map(|id| {
            let d = ctx.described.iter().find(|f| &f.id == id);
            json!({
                "id": id,
                "type": d.and_then(|f| f.kind.clone()).or_else(|| types.get(id).cloned()),
                "description": d.and_then(|f| f.description.clone()),
                "dataset": d.and_then(|f| f.dataset_name.clone().or(f.dataset_id.clone())),
                "datasetCategory": d.and_then(|f| f.dataset_category.clone()),
                "datasetDescription": d.and_then(|f| f.dataset_description.clone()),
            })
        })
        .collect();
    let s = &ctx.settings;
    json!({
        "expression": ctx.expression,
        "steps": ctx.split.steps.iter().map(|st| json!({
            "step": display_key(&st.key),
            "operator": st.operator,
            "code": shown(&st.code, &ctx.split),
            "full": st.full,
        })).collect::<Vec<_>>(),
        "resultLine": shown(&ctx.split.result_code, &ctx.split),
        "operators": operators,
        "fields": fields,
        "settings": {
            "region": s.region, "universe": s.universe, "delay": s.delay, "decay": s.decay,
            "neutralization": s.neutralization, "truncation": s.truncation,
        },
        "namePrefix": name_prefix(s),
    })
}

/// The AI's answer read into a draft (names keyed by placeholder).
fn from_answer(v: &Value, split: &Split) -> Draft {
    let s = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let mut names = BTreeMap::new();
    for item in v.get("stepNames").and_then(Value::as_array).into_iter().flatten() {
        let step = item
            .get("step")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if let Some(st) = split
            .steps
            .iter()
            .find(|st| display_key(&st.key) == step || st.key == step)
        {
            names.insert(st.key.clone(), name.to_string());
        }
    }
    Draft {
        names,
        title: s("title"),
        hypothesis: s("hypothesis"),
        implementation: s("implementation"),
        idea: s("idea"),
        data_rationale: s("dataRationale"),
        operator_rationale: s("operatorRationale"),
    }
}

/// A draft with plain names and no text, for you to write when no AI is connected.
fn starter(split: &Split) -> Draft {
    let mut used = BTreeSet::new();
    let names = split
        .steps
        .iter()
        .enumerate()
        .map(|(i, st)| {
            let mut n = format!("{}_{}", st.operator.to_ascii_lowercase(), i + 1);
            while !used.insert(n.clone()) {
                n.push('_');
            }
            (st.key.clone(), n)
        })
        .collect();
    Draft {
        names,
        ..Draft::default()
    }
}

/// The alpha's name on BRAIN.
fn alpha_name(ctx: &Context, d: &Draft) -> String {
    format!("{}{}", name_prefix(&ctx.settings), d.title.trim())
}

/// The description written on BRAIN.
pub fn description(d: &Draft) -> String {
    format!(
        "Idea: {}\n\nRationale for data used: {}\n\nRationale for operators used: {}",
        d.idea.trim(),
        d.data_rationale.trim(),
        d.operator_rationale.trim()
    )
}

/// The rewritten code: the comment, then the named steps.
fn code(ctx: &Context, d: &Draft) -> Result<String, String> {
    let comment = steps::comment_block(&d.hypothesis, &d.implementation);
    let code = ctx.split.render(&d.names, Some(&comment))?;
    if !steps::same_alpha(&ctx.expression, &code) {
        return Err("the rewritten code is not the same alpha as the original".into());
    }
    Ok(code)
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn numbers_in(text: &str) -> Vec<(String, f64)> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
        .map(|w| w.trim_matches('.'))
        .filter(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .filter_map(|w| w.parse::<f64>().ok().map(|n| (w.to_string(), n)))
        .collect()
}

fn sentences(text: &str) -> usize {
    text.split(['.', '!', '?'])
        .filter(|s| s.trim().chars().any(char::is_alphabetic))
        .count()
}

fn valid_name(n: &str) -> bool {
    let mut chars = n.chars();
    (2..=40).contains(&n.len())
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !n.starts_with("__")
}

/// What is wrong with a draft (empty: it can be simulated).
fn problems(ctx: &Context, catalog: &dyn Catalog, d: &Draft) -> Vec<String> {
    let mut out = Vec::new();
    let reference = crate::opref::reference();
    // Names.
    let mut seen = BTreeSet::new();
    for st in &ctx.split.steps {
        let label = display_key(&st.key);
        let Some(n) = d.names.get(&st.key).map(|n| n.trim()).filter(|n| !n.is_empty()) else {
            out.push(format!("{label} ({}) has no name", st.operator));
            continue;
        };
        if !valid_name(n) {
            out.push(format!(
                "`{n}` is not a valid name: lowercase letters, digits and underscores, 2 to 40 characters, starting with a letter"
            ));
        } else if reference.contains_key(n) || ctx.idents.contains(n) || catalog.field(n).is_some() {
            out.push(format!(
                "`{n}` is an operator or a data field; name the step for what it means"
            ));
        } else if pw_fx::canon::CONSTANTS.iter().any(|c| c.eq_ignore_ascii_case(n)) {
            out.push(format!("`{n}` is a reserved word"));
        }
        if !seen.insert(n.to_string()) {
            out.push(format!("`{n}` names two steps; every step needs its own name"));
        }
    }
    // Title.
    let t = d.title.trim();
    if !(3..=40).contains(&t.len())
        || !t.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        || !t.chars().all(|c| c.is_ascii_alphanumeric())
    {
        out.push("the title must be CamelCase letters and digits, 3 to 40 characters (for example TopicSpreadPeak)".into());
    }
    // The texts.
    let texts: [(&str, &str, usize); 5] = [
        ("HYPOTHESIS", &d.hypothesis, MAX_HYPOTHESIS),
        ("IMPLEMENTATION", &d.implementation, MAX_IMPLEMENTATION),
        ("Idea", &d.idea, MAX_IDEA),
        ("Rationale for data used", &d.data_rationale, MAX_DATA),
        (
            "Rationale for operators used",
            &d.operator_rationale,
            MAX_OPERATORS,
        ),
    ];
    for (label, text, max) in texts {
        let n = text.trim().chars().count();
        if n == 0 {
            out.push(format!("{label} is empty"));
        } else if n > max {
            out.push(format!("{label} is {n} characters; keep it under {max}"));
        }
    }
    for (label, text) in [("HYPOTHESIS", &d.hypothesis), ("Idea", &d.idea)] {
        if sentences(text) > 3 {
            out.push(format!("{label} should be one or two sentences"));
        }
    }
    // Everything the alpha uses is explained.
    let has = |text: &str, w: &str| words(text).iter().any(|x| x == w);
    for f in &ctx.fields {
        if !has(&d.data_rationale, f) {
            out.push(format!("Rationale for data used does not name {f}"));
        }
    }
    for op in &ctx.operators {
        if !has(&d.operator_rationale, op) {
            out.push(format!("Rationale for operators used does not name {op}"));
        }
        if !has(&d.implementation, op) {
            out.push(format!("IMPLEMENTATION does not name {op}"));
        }
    }
    // Nothing the alpha does not use, and no numbers that are not in it.
    let names: BTreeSet<&str> = d.names.values().map(|n| n.trim()).collect();
    let mut flagged = BTreeSet::new();
    for (_, text, _) in texts {
        for w in words(text) {
            if !w.contains('_')
                || ctx.idents.contains(&w)
                || names.contains(w.as_str())
                || !flagged.insert(w.clone())
            {
                continue;
            }
            if w.eq_ignore_ascii_case(&alpha_name(ctx, d)) {
                continue;
            }
            if reference.contains_key(&w) {
                out.push(format!(
                    "the text mentions {w}, an operator this alpha does not use"
                ));
            } else {
                out.push(format!("the text mentions {w}, which is not in this alpha"));
            }
        }
        for (raw, n) in numbers_in(text) {
            let known = ctx.numbers.iter().any(|k| (k - n).abs() < 1e-9);
            if !known && flagged.insert(format!("#{raw}")) {
                out.push(format!(
                    "the text quotes {raw}, which is not a number in the expression or its settings"
                ));
            }
        }
    }
    if description(d).chars().count() < MIN_DESCRIPTION + 60 {
        out.push(format!(
            "the description is too short; BRAIN asks for at least {MIN_DESCRIPTION} characters of explanation"
        ));
    }
    if out.is_empty()
        && let Err(e) = code(ctx, d)
    {
        out.push(e);
    }
    out
}

/// Writes a draft for an alpha: the AI when one is connected (asked once more with what to fix when
/// its first answer has problems), else a starter with plain names for you to complete. Saved.
pub async fn write(
    store: &Store,
    catalog: &(dyn Catalog + Sync),
    crew: &dyn crate::crew::Crew,
    alpha_id: &str,
) -> Result<WriteupView, String> {
    let ctx = context(store, catalog, alpha_id)?;
    let mut f = facts(&ctx, store);
    let (draft, from_ai, note) = match crew.writeup(&f).await {
        Ok(v) => {
            let first = from_answer(&v, &ctx.split);
            let wrong = problems(&ctx, catalog, &first);
            if wrong.is_empty() {
                (first, true, None)
            } else {
                f["problems"] = json!(wrong);
                f["previous"] = v;
                match crew.writeup(&f).await {
                    Ok(v2) => {
                        let second = from_answer(&v2, &ctx.split);
                        let wrong2 = problems(&ctx, catalog, &second);
                        if wrong2.len() <= wrong.len() {
                            (second, true, None)
                        } else {
                            (first, true, None)
                        }
                    }
                    Err(_) => (first, true, None),
                }
            }
        }
        Err(e) => (
            starter(&ctx.split),
            false,
            Some(format!(
                "{e}. The steps are named plainly; write the text yourself."
            )),
        ),
    };
    let value = serde_json::to_value(&draft).map_err(|e| e.to_string())?;
    store
        .put_writeup_draft(alpha_id, &value, from_ai, note.as_deref())
        .map_err(|e| e.to_string())?;
    view(store, catalog, alpha_id)
}

/// Saves your edits to a draft; the write-up starts again from the draft.
pub fn save(
    store: &Store,
    catalog: &dyn Catalog,
    alpha_id: &str,
    draft: &Draft,
) -> Result<WriteupView, String> {
    let ctx = context(store, catalog, alpha_id)?;
    // Only names of real steps are kept.
    let mut d = draft.clone();
    d.names.retain(|k, _| ctx.split.steps.iter().any(|s| &s.key == k));
    let from_ai = store
        .writeup(alpha_id)
        .map_err(|e| e.to_string())?
        .is_some_and(|w| w.from_ai);
    let value = serde_json::to_value(&d).map_err(|e| e.to_string())?;
    store
        .put_writeup_draft(alpha_id, &value, from_ai, Some("edited by you"))
        .map_err(|e| e.to_string())?;
    view(store, catalog, alpha_id)
}

fn stored_draft(row: &WriteupRow) -> Draft {
    serde_json::from_value(row.draft.clone()).unwrap_or_default()
}

/// The write-up of an alpha as it stands (state `none` when none was started).
pub fn view(store: &Store, catalog: &dyn Catalog, alpha_id: &str) -> Result<WriteupView, String> {
    let ctx = context(store, catalog, alpha_id)?;
    let row = store.writeup(alpha_id).map_err(|e| e.to_string())?;
    let draft = row.as_ref().map(stored_draft).unwrap_or_default();
    let started = row.is_some();
    let wrong = if started {
        problems(&ctx, catalog, &draft)
    } else {
        Vec::new()
    };
    let preview = code(&ctx, &draft).ok();
    let detail = row.as_ref().and_then(|r| r.detail.clone()).unwrap_or(Value::Null);
    let comparison: Vec<MetricPair> = detail
        .get("comparison")
        .and_then(|c| serde_json::from_value(c.clone()).ok())
        .unwrap_or_default();
    Ok(WriteupView {
        alpha_id: alpha_id.to_string(),
        state: row
            .as_ref()
            .map_or_else(|| "none".to_string(), |r| r.state.clone()),
        from_ai: row.as_ref().is_some_and(|r| r.from_ai),
        note: row.as_ref().and_then(|r| r.note.clone()),
        steps: ctx
            .split
            .steps
            .iter()
            .map(|st| StepView {
                key: st.key.clone(),
                label: display_key(&st.key),
                operator: st.operator.clone(),
                code: shown(&st.code, &ctx.split),
                full: st.full.clone(),
            })
            .collect(),
        result_line: shown(&ctx.split.result_code, &ctx.split),
        expression: ctx.expression.clone(),
        problems: wrong,
        code: row.as_ref().and_then(|r| r.code.clone()).or(preview),
        name_prefix: name_prefix(&ctx.settings),
        name: alpha_name(&ctx, &draft),
        description: description(&draft),
        trial_id: row.as_ref().and_then(|r| r.trial_id.clone()),
        new_alpha_id: row.as_ref().and_then(|r| r.new_alpha_id.clone()),
        comparison,
        message: detail.get("message").and_then(Value::as_str).map(str::to_string),
        draft,
    })
}

/// Queues the rewritten code with the original's settings, once the draft has no problems.
pub fn queue(store: &Store, catalog: &dyn Catalog, alpha_id: &str) -> Result<WriteupView, String> {
    let ctx = context(store, catalog, alpha_id)?;
    let row = store
        .writeup(alpha_id)
        .map_err(|e| e.to_string())?
        .ok_or("write the draft first")?;
    if matches!(row.state.as_str(), "queued" | "described" | "ready") {
        return view(store, catalog, alpha_id);
    }
    let draft = stored_draft(&row);
    let wrong = problems(&ctx, catalog, &draft);
    if !wrong.is_empty() {
        return Err(format!("fix the draft first: {}", wrong.join("; ")));
    }
    let code = code(&ctx, &draft)?;
    let req = ManualRequest {
        expression: code.clone(),
        settings: ctx.settings.clone(),
        label: Some(format!("write-up · {}", alpha_name(&ctx, &draft))),
        hypothesis_id: None,
        kind: SimulationKind::Regular,
        selection: None,
        combo: None,
    };
    let parent = store
        .trial_for_alpha(alpha_id)
        .map_err(|e| e.to_string())?
        .map(|t| t.id);
    let link = TrialLink {
        kind: TrialKind::Diagnostic,
        origin: Origin::Human,
        parent_trial_id: parent,
        capsule: json!({ "writeupOf": alpha_id }),
    };
    // The rewrite is the same alpha by design, so the duplicate check would only find the original.
    let queued = queue_linked(store, catalog, &[(&req, link)], true).map_err(|e| e.to_string())?;
    let q = queued.into_iter().next().ok_or("nothing was queued")?;
    if let Some(e) = q.error {
        return Err(e);
    }
    let trial = q.trial_id.ok_or("nothing was queued")?;
    store
        .set_writeup_queued(alpha_id, &code, &trial)
        .map_err(|e| e.to_string())?;
    view(store, catalog, alpha_id)
}

/// The original's and the rewrite's numbers side by side; `same` when every number both have agrees.
pub fn compare(original: &Metrics, rewritten: &Metrics) -> (bool, Vec<MetricPair>) {
    let pairs = [
        ("sharpe", original.sharpe, rewritten.sharpe),
        ("fitness", original.fitness, rewritten.fitness),
        ("turnover", original.turnover, rewritten.turnover),
        ("returns", original.returns, rewritten.returns),
        ("drawdown", original.drawdown, rewritten.drawdown),
        ("margin", original.margin, rewritten.margin),
    ];
    let rows: Vec<MetricPair> = pairs
        .iter()
        .map(|(m, a, b)| MetricPair {
            metric: (*m).to_string(),
            original: *a,
            rewritten: *b,
            same: match (a, b) {
                (Some(x), Some(y)) => (x - y).abs() <= 0.005 + 0.005 * x.abs(),
                _ => true,
            },
        })
        .collect();
    let compared = original.sharpe.is_some() && rewritten.sharpe.is_some();
    (compared && rows.iter().all(|r| r.same), rows)
}

/// Moves a write-up on as far as it can: reads the re-simulation; when its numbers match the
/// original's, writes the name and description on BRAIN. It never runs the submission check or asks
/// for correlations. Call it again later while it is `queued`.
pub async fn advance(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    alpha_id: &str,
) -> Result<(), String> {
    let Some(row) = store.writeup(alpha_id).map_err(|e| e.to_string())? else {
        return Ok(());
    };
    let set = |state: &str, new: Option<&str>, detail: Value| {
        store
            .set_writeup_state(alpha_id, state, new, Some(&detail))
            .map_err(|e| e.to_string())
    };
    match row.state.as_str() {
        "queued" => {
            let Some(trial_id) = row.trial_id.as_deref() else {
                return set(
                    "failed",
                    None,
                    json!({"message": "the re-simulation was not recorded"}),
                );
            };
            let trial = store.trial(trial_id).map_err(|e| e.to_string())?;
            match trial.state.as_str() {
                "failed" | "cancelled" => {
                    return set(
                        "failed",
                        None,
                        json!({"message": format!("the re-simulation {}; see the Queue, fix the draft or queue it again", trial.state)}),
                    );
                }
                "done" => {}
                _ => return Ok(()),
            }
            let Some(new_id) = trial.alpha_id.clone() else {
                return Ok(());
            };
            let Ok(new_alpha) = store.alpha(&new_id) else {
                // Not mirrored yet.
                return Ok(());
            };
            let original = store
                .alpha_metric(alpha_id, "is")
                .map_err(|e| e.to_string())?
                .or_else(|| {
                    store
                        .alpha(alpha_id)
                        .ok()
                        .and_then(|a| a.in_sample.as_ref().map(Metrics::from))
                })
                .unwrap_or_default();
            let rewritten = store
                .alpha_metric(&new_id, "is")
                .map_err(|e| e.to_string())?
                .or_else(|| new_alpha.in_sample.as_ref().map(Metrics::from))
                .unwrap_or_default();
            let (same, rows) = compare(&original, &rewritten);
            if !same {
                return set(
                    "mismatch",
                    Some(&new_id),
                    json!({
                        "message": "the rewritten alpha's numbers differ from the original's, so nothing was written on BRAIN",
                        "comparison": rows,
                    }),
                );
            }
            let draft = stored_draft(&row);
            let prefix = store
                .alpha(alpha_id)
                .ok()
                .and_then(|a| a.settings)
                .or_else(|| new_alpha.settings.clone())
                .map(|s| name_prefix(&s))
                .unwrap_or_default();
            let edit = PropertyEdit {
                name: Some(format!("{prefix}{}", draft.title.trim())),
                description: Some(description(&draft)),
                ..PropertyEdit::default()
            };
            let report = edit_properties(session, store, governor, std::slice::from_ref(&new_id), &edit)
                .await
                .map_err(|e| e.to_string())?;
            let outcome = report.outcomes.first();
            if !outcome.is_some_and(|o| o.ok) {
                return set(
                    "failed",
                    Some(&new_id),
                    json!({
                        "message": format!(
                            "BRAIN did not take the name and description: {}",
                            outcome.and_then(|o| o.note.clone()).unwrap_or_else(|| "no reason given".into())
                        ),
                        "comparison": rows,
                    }),
                );
            }
            // Done: the submission check (which has BRAIN compute correlations) is yours to run.
            set(
                "ready",
                Some(&new_id),
                json!({"message": "same alpha; name and description written on BRAIN. Open it and run Check submission when you are ready; nothing else is asked of BRAIN", "comparison": rows}),
            )
        }
        // Written by an earlier version that went on to check by itself: it stops here instead.
        "described" => set("ready", None, row.detail.clone().unwrap_or(Value::Null)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use pw_fx::NoCatalog;

    fn ctx(expression: &str) -> Context {
        let split = steps::split(expression).unwrap();
        let report = pw_fx::check(expression, &NoCatalog, &pw_fx::CheckOptions::default());
        let an = report.analysis.unwrap();
        let mut idents = BTreeSet::new();
        let mut numbers = vec![0.0, 1.0, 1.0, 0.0, 0.08];
        let parsed = pw_fx::parse(expression);
        for stmt in &parsed.program.stmts {
            if let StmtKind::Expr(e) = &stmt.kind {
                e.walk(&mut |x| match &x.kind {
                    ExprKind::Ident(n) => {
                        idents.insert(n.clone());
                    }
                    ExprKind::Call { callee, .. } => {
                        idents.insert(callee.name.clone());
                    }
                    ExprKind::Number { value, .. } => numbers.push(*value),
                    _ => {}
                });
            }
        }
        for id in idents.iter() {
            for run in id.split(|c: char| !c.is_ascii_digit()).filter(|r| !r.is_empty()) {
                numbers.push(run.parse().unwrap());
            }
        }
        Context {
            expression: expression.into(),
            settings: Settings {
                region: "usa".into(),
                delay: 1,
                truncation: 0.08,
                ..Settings::usa_default()
            },
            fields: an.fields.iter().map(|f| f.name.clone()).collect(),
            operators: an.calls.keys().cloned().collect(),
            split,
            idents,
            numbers,
            described: Vec::new(),
        }
    }

    fn example(c: &Context) -> Draft {
        let keys: Vec<String> = c.split.steps.iter().map(|s| s.key.clone()).collect();
        Draft {
            names: BTreeMap::from([
                (keys[0].clone(), "topic_spread".to_string()),
                (keys[1].clone(), "peak_spread".to_string()),
            ]),
            title: "TopicSpreadPeak".into(),
            hypothesis: "Stocks whose topic 14 exposure has recently shown the widest spread carry more narrative uncertainty and tend to underperform.".into(),
            implementation: "vec_range on oth416_topic_14 gives the daily spread of the topic vector, ts_max takes its 90-day peak, and the sign is flipped to short high-spread names.".into(),
            idea: "A wide spread in a stock's topic 14 exposure signals an unsettled narrative. High uncertainty predicts weaker forward returns.".into(),
            data_rationale: "I use oth416_topic_14 because it is a vector of topic exposures. Its spread captures how much disagreement or instability surrounds the stock's narrative.".into(),
            operator_rationale: "I use vec_range to reduce the vector to one daily spread value. I use ts_max over 90 days to keep the strongest recent uncertainty episode, which makes the signal persistent. The negative sign shorts high-uncertainty names.".into(),
        }
    }

    const EXPR: &str = "-ts_max(vec_range(oth416_topic_14), 90)";

    #[test]
    fn the_worked_example_passes_and_renders_as_written() {
        let c = ctx(EXPR);
        let d = example(&c);
        assert!(
            problems(&c, &NoCatalog, &d).is_empty(),
            "{:?}",
            problems(&c, &NoCatalog, &d)
        );
        let code = code(&c, &d).unwrap();
        assert!(code.starts_with("/*\nHYPOTHESIS: Stocks whose topic 14"));
        assert!(code.ends_with(
            "*/\ntopic_spread = vec_range(oth416_topic_14);\npeak_spread = ts_max(topic_spread, 90);\n-peak_spread"
        ));
        assert_eq!(alpha_name(&c, &d), "USA_D1_TopicSpreadPeak");
        let desc = description(&d);
        assert!(desc.starts_with("Idea: A wide spread"));
        assert!(desc.contains("\n\nRationale for data used: I use oth416_topic_14"));
        assert!(desc.contains("\n\nRationale for operators used: I use vec_range"));
    }

    #[test]
    fn invented_operators_fields_numbers_and_gaps_are_caught() {
        let c = ctx(EXPR);
        let mut d = example(&c);
        d.operator_rationale = "I use ts_rank over 60 days on oth416_topic_15.".into();
        let p = problems(&c, &NoCatalog, &d).join("\n");
        assert!(p.contains("does not name vec_range"), "{p}");
        assert!(p.contains("ts_rank, an operator this alpha does not use"), "{p}");
        assert!(p.contains("oth416_topic_15, which is not in this alpha"), "{p}");
        assert!(p.contains("quotes 60"), "{p}");

        let mut d = example(&c);
        let k0 = c.split.steps[0].key.clone();
        d.names.insert(k0.clone(), "ts_max".into());
        assert!(
            problems(&c, &NoCatalog, &d)
                .iter()
                .any(|x| x.contains("is an operator or a data field"))
        );
        d.names.insert(k0.clone(), "peak_spread".into());
        assert!(
            problems(&c, &NoCatalog, &d)
                .iter()
                .any(|x| x.contains("names two steps"))
        );
        d.names.insert(k0, "Bad Name".into());
        assert!(
            problems(&c, &NoCatalog, &d)
                .iter()
                .any(|x| x.contains("not a valid name"))
        );

        let mut d = example(&c);
        d.title = "USA_D1_Topic".into();
        d.data_rationale = String::new();
        let p = problems(&c, &NoCatalog, &d).join("\n");
        assert!(p.contains("title must be CamelCase"), "{p}");
        assert!(p.contains("Rationale for data used is empty"), "{p}");
    }

    #[test]
    fn the_ai_answer_maps_step_labels_to_steps() {
        let c = ctx(EXPR);
        let v = json!({
            "stepNames": [{"step": "step2", "name": "peak_spread"}, {"step": "step1", "name": "topic_spread"}],
            "title": "TopicSpreadPeak", "hypothesis": "h", "implementation": "i", "idea": "x",
            "dataRationale": "d", "operatorRationale": "o"
        });
        let d = from_answer(&v, &c.split);
        assert_eq!(d.names[&c.split.steps[0].key], "topic_spread");
        assert_eq!(d.names[&c.split.steps[1].key], "peak_spread");
        let s = starter(&c.split);
        assert_eq!(s.names[&c.split.steps[0].key], "vec_range_1");
        assert!(s.idea.is_empty());
        assert!(
            !problems(&c, &NoCatalog, &s)
                .iter()
                .any(|p| p.contains("not a valid name"))
        );
    }

    #[test]
    fn the_same_alpha_must_have_the_same_numbers() {
        let a = Metrics {
            sharpe: Some(1.52),
            fitness: Some(1.1),
            turnover: Some(0.12),
            ..Metrics::default()
        };
        assert!(compare(&a, &a).0);
        let b = Metrics {
            sharpe: Some(1.40),
            ..a
        };
        let (same, rows) = compare(&a, &b);
        assert!(!same);
        assert!(!rows.iter().find(|r| r.metric == "sharpe").unwrap().same);
        assert!(
            !compare(&Metrics::default(), &a).0,
            "nothing to compare is not a match"
        );
    }
}
