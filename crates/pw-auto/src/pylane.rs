//! The Python lane (roadmap 11): a Fast Expression written as a BRAIN Python alpha, by the operator
//! kit's compiler (102 operators, statements, stateful operators, field preparation) or Pitwall's
//! rules, by the AI Engineer from BRAIN's five-part prompt when neither can (or when you ask), and
//! every result checked against BRAIN's Python rules before it is offered; new Python alphas
//! drafted from the matrix fields you choose; and research batches (directions, your own ideas,
//! operator grids, refinements of finished results) compiled, checked and ready to simulate in
//! the Race queue, one simulation each.

use pw_brain::Settings;
use pw_pyalpha::PyReport;
use pw_pyalpha::translate::{Translation, translate_best as translate};
use pw_store::Store;
use pw_store::catalog::ScopeKey;
use serde::Serialize;
use serde_json::{Value, json};

use crate::crew::Crew;

/// A translation offered for the Python bench.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyTranslation {
    /// The code offered (the rules' when they could, the Engineer's otherwise), if any.
    pub code: Option<String>,
    /// `rules` or the crew that wrote it.
    pub by: Option<String>,
    /// The lookback the code needs.
    pub lookback: u32,
    /// The offered code checked against BRAIN's Python rules.
    pub report: Option<PyReport>,
    /// What the rules made of it (what they could not translate, keywords left out).
    pub rules: Translation,
    /// The Engineer's notes, or why it could not translate.
    pub ai_notes: Option<String>,
    pub ai_error: Option<String>,
}

/// The rules Python alphas must follow, as BRAIN documents them (part four of the prompt).
const PYTHON_RULES: &str = "The cell imports `from brain.alphas import alpha`, `import numpy as np` and \
`import numpy.typing as npt`, nothing else. Helpers live at module level. Exactly one function is decorated \
@alpha(data=[...], store=[...]), listing every field it reads and every store name it keeps, and takes \
(data, store). data.FIELD is a read-only float array of days by instruments, today last (data.FIELD[-1]), as \
many rows as the lookback setting; matrix and group fields (sector, industry… as labels), no vector fields; data.universe says which instruments \
are in the universe today. store keeps values between days; store.extend(name=np.float32(0)) gives the default \
for new instruments and takes NumPy scalars only. Return today's vector, one value per instrument, as float32 \
(NaN where there is no value), with instruments outside the universe set to NaN. No GLB region, no \
multi-simulation.";

/// The worked example (part five): a short expression and its translation by the rules.
fn worked_example() -> Value {
    let fx = "rank(-ts_delta(close, 5))";
    json!({ "fastExpression": fx, "python": translate(fx).code.unwrap_or_default() })
}

/// Operators' and fields' descriptions for an expression, from the synced catalog.
fn descriptions(store: &Store, expression: &str, settings: &Settings) -> (Vec<Value>, Vec<Value>) {
    let report = pw_fx::check(expression, &pw_fx::NoCatalog, &pw_fx::CheckOptions::default());
    let Some(a) = report.analysis else {
        return (Vec::new(), Vec::new());
    };
    let ops: Vec<Value> = store
        .operators(false)
        .unwrap_or_default()
        .into_iter()
        .filter(|o| a.calls.contains_key(&o.name))
        .map(|o| json!({ "name": o.name, "definition": o.definition, "description": o.description }))
        .collect();
    let scope = ScopeKey::new(
        &settings.instrument_type,
        &settings.region,
        settings.delay,
        &settings.universe,
    );
    let names: Vec<&str> = a.fields.iter().map(|f| f.name.as_str()).collect();
    let fields: Vec<Value> = store
        .field_pool(&scope)
        .unwrap_or_default()
        .into_iter()
        .filter(|f| names.iter().any(|n| n.eq_ignore_ascii_case(&f.id)))
        .map(|f| json!({ "id": f.id, "type": f.kind, "description": f.description, "dataset": f.dataset_id }))
        .collect();
    (ops, fields)
}

/// Translates `expression` for the Python bench: the rules first; the Engineer when they cannot
/// translate it, or when `ai` asks for it, with a provider connected.
pub async fn translate_for_bench(
    store: &Store,
    crew: &dyn Crew,
    catalog: &(dyn pw_fx::Catalog + Sync),
    expression: &str,
    settings: &Settings,
    ai: bool,
) -> PyTranslation {
    let rules = translate(expression);
    let mut out = PyTranslation {
        code: rules.code.clone(),
        by: rules.code.as_ref().map(|_| "rules".to_string()),
        lookback: rules.lookback,
        report: rules.code.as_deref().map(|c| pw_pyalpha::check(c, catalog)),
        rules,
        ai_notes: None,
        ai_error: None,
    };
    let has_ai = crew.name() != "rules";
    if !(ai || out.code.is_none()) || !has_ai {
        if out.code.is_none() && !has_ai {
            out.ai_error = Some(
                "the rules cannot translate it and no AI provider is connected (Settings → AI & crew)".into(),
            );
        }
        return out;
    }
    let (operators, fields) = descriptions(store, expression, settings);
    let facts = json!({
        "fastExpression": expression,
        "operators": operators,
        "fields": fields,
        "pythonRules": PYTHON_RULES,
        "workedExample": worked_example(),
        "region": settings.region,
        "delay": settings.delay,
        "universe": settings.universe,
    });
    match crew.translate_python(&facts).await {
        Ok((code, notes)) => {
            let report = pw_pyalpha::check(&code, catalog);
            // The Engineer's code is offered when it passes, or when the rules had nothing.
            if report.is_simulatable() || out.code.is_none() {
                out.code = Some(code);
                out.by = Some(crew.answered_by());
                out.report = Some(report);
            }
            out.ai_notes = (!notes.trim().is_empty()).then_some(notes);
        }
        Err(e) => out.ai_error = Some(e),
    }
    out
}

/// A Python draft offered on the bench, checked.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyBenchDraft {
    pub name: String,
    pub idea: String,
    pub code: String,
    pub fields: Vec<String>,
    /// Days of history it reads (the lookback to set in BRAIN), when known.
    pub lookback: u32,
    /// `rules` or the crew that wrote it.
    pub by: String,
    pub report: PyReport,
}

/// What drafting produced.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyGeneration {
    pub drafts: Vec<PyBenchDraft>,
    /// The matrix fields drafted from.
    pub fields: Vec<String>,
    /// Fields left out, with why (not a matrix field, not in this scope's catalog).
    pub skipped: Vec<String>,
    pub ai_error: Option<String>,
}

/// The most drafts asked for at once: small samples, checked one by one.
pub const MAX_DRAFTS: usize = 12;

/// The fields' kinds and descriptions in this scope, when the catalog has them.
fn scope_fields(store: &Store, settings: &Settings) -> Vec<pw_store::catalog::PoolField> {
    let scope = ScopeKey::new(
        &settings.instrument_type,
        &settings.region,
        settings.delay,
        &settings.universe,
    );
    store.field_pool(&scope).unwrap_or_default()
}

/// Drafts up to `count` Python alphas from `fields` (matrix and group fields): the rules' drafts, and
/// the Engineer's too when `ai` asks and a provider is connected. Each is checked before it is
/// offered; ones that fail the checks are dropped.
#[allow(clippy::too_many_arguments)]
pub async fn generate_for_bench(
    store: &Store,
    crew: &dyn Crew,
    // Drafts are checked against this scope's own field kinds (built below), not the global
    // compiler catalog, so the caller's catalog is no longer read here.
    _catalog: &(dyn pw_fx::Catalog + Sync),
    fields: &[String],
    settings: &Settings,
    count: usize,
    seed: u64,
    ai: bool,
) -> PyGeneration {
    let count = count.clamp(1, MAX_DRAFTS);
    let pool = scope_fields(store, settings);
    let mut chosen: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    for f in fields.iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
        if chosen.iter().any(|c| c.eq_ignore_ascii_case(f)) {
            continue;
        }
        match pool.iter().find(|p| p.id.eq_ignore_ascii_case(f)) {
            Some(p) if !p.kind.eq_ignore_ascii_case("MATRIX") && !p.kind.eq_ignore_ascii_case("GROUP") => {
                skipped.push(format!(
                    "{f}: a {} field; Python alphas read matrix and group fields",
                    p.kind.to_lowercase()
                ));
            }
            Some(p) => chosen.push(p.id.clone()),
            // Not in this scope's synced catalog: kept when the name says nothing against it.
            None if pw_pyalpha::is_identifier(f) => chosen.push(f.to_string()),
            None => skipped.push(format!("{f}: not a field name Python can read")),
        }
    }
    let mut out = PyGeneration {
        drafts: Vec::new(),
        fields: chosen.clone(),
        skipped,
        ai_error: None,
    };
    if chosen.is_empty() {
        out.ai_error = Some("choose at least one matrix field to draft from".into());
        return out;
    }
    // Check drafts against this scope's own field kinds (the chosen fields are matrix or group
    // here), not the global compiler catalog, which can wrongly report a scope-matrix field as a
    // vector and reject every draft with PY0009.
    let mut field_check = pw_fx::MemoryCatalog::default();
    for f in &chosen {
        let group = pool
            .iter()
            .any(|p| &p.id == f && p.kind.eq_ignore_ascii_case("GROUP"));
        field_check.add_field(pw_fx::FieldInfo {
            id: f.clone(),
            kind: if group {
                pw_fx::FieldKind::Group
            } else {
                pw_fx::FieldKind::Matrix
            },
            dataset: None,
            category: None,
        });
    }
    let ai_share = if ai && crew.name() != "rules" {
        count.div_ceil(2)
    } else {
        0
    };
    if ai_share > 0 {
        let described: Vec<Value> = chosen
            .iter()
            .map(|f| {
                let p = pool.iter().find(|p| &p.id == f);
                json!({ "id": f, "type": "MATRIX", "description": p.and_then(|p| p.description.clone()), "dataset": p.and_then(|p| p.dataset_id.clone()) })
            })
            .collect();
        let example = pw_pyalpha::generate::generate(&chosen, 1, seed ^ 0x5eed)
            .into_iter()
            .next();
        let facts = json!({
            "fields": described,
            "count": ai_share,
            "pythonRules": PYTHON_RULES,
            "workedExample": example.map(|d| d.code),
            "region": settings.region,
            "delay": settings.delay,
            "universe": settings.universe,
            "avoid": "the worked example's mechanism and helpers; ranks of one field's level alone",
            "invent": "Use one signal transform and at most two fields. Prefer a change, mean, spread or guarded ratio with one rank or z-score. Keep helper code short.",
        });
        match crew.draft_python(&facts).await {
            Ok(drafts) => {
                for (name, idea, code) in drafts.into_iter().take(ai_share) {
                    let report = pw_pyalpha::check(&code, &field_check);
                    if !report.is_simulatable() {
                        continue;
                    }
                    // Only the fields you chose and the known groups: a draft that brings in
                    // another field (adjfactor, a group you did not name) is left out.
                    if let Some(extra) = foreign_field(&code, &chosen) {
                        out.skipped.push(format!(
                            "an AI draft read {extra}, which you did not choose: left out"
                        ));
                        continue;
                    }
                    let used: Vec<String> = chosen
                        .iter()
                        .filter(|f| code.contains(&format!("data.{f}")))
                        .cloned()
                        .collect();
                    out.drafts.push(PyBenchDraft {
                        lookback: pw_pyalpha::lookback_needed(&code).max(1),
                        name: if name.is_empty() {
                            "engineer_draft".into()
                        } else {
                            name
                        },
                        idea,
                        code,
                        fields: used,
                        by: crew.answered_by(),
                        report,
                    });
                }
                if out.drafts.is_empty() {
                    out.ai_error = Some("the Engineer's drafts did not pass BRAIN's Python rules; the rules drafted these instead".into());
                }
            }
            Err(e) => out.ai_error = Some(e),
        }
    } else if ai {
        out.ai_error =
            Some("no AI provider is connected (Settings → AI & crew); the rules drafted these".into());
    }
    let wanted = count - out.drafts.len();
    for d in pw_pyalpha::generate::generate(&chosen, wanted, seed) {
        let report = pw_pyalpha::check(&d.code, &field_check);
        if !report.is_simulatable() || out.drafts.iter().any(|o| o.name == d.name) {
            continue;
        }
        out.drafts.push(PyBenchDraft {
            name: d.name,
            idea: d.idea,
            code: d.code,
            fields: d.fields,
            lookback: d.lookback,
            by: "rules".into(),
            report,
        });
    }
    out
}

/// The first field a Python draft reads that is neither one you chose, a known group
/// ([`pw_pyalpha::kit::GROUP_NAMES`]) nor `universe`: from `data.<field>` and the `@alpha(data=[…])`
/// list.
fn foreign_field(code: &str, chosen: &[String]) -> Option<String> {
    let allowed = |f: &str| {
        f == "universe"
            || chosen.iter().any(|c| c.eq_ignore_ascii_case(f))
            || pw_pyalpha::kit::GROUP_NAMES.contains(&f.to_ascii_lowercase().as_str())
    };
    let ident = |s: &str| -> String {
        s.chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect()
    };
    let mut read: Vec<String> = code
        .match_indices("data.")
        .filter(|(i, _)| {
            // `data.x`, not `metadata.x` or `self_data.x`.
            *i == 0 || !code[..*i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        })
        .map(|(i, _)| ident(&code[i + 5..]))
        .filter(|f| !f.is_empty() && !matches!(f.as_str(), "shape"))
        .collect();
    if let Some(start) = code.find("data=[") {
        let rest = &code[start + 6..];
        if let Some(end) = rest.find(']') {
            read.extend(
                rest[..end]
                    .split(',')
                    .map(|x| x.trim().trim_matches(|c| c == '"' || c == '\''))
                    .filter(|x| !x.is_empty())
                    .map(str::to_string),
            );
        }
    }
    read.into_iter().find(|f| !allowed(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_rules_translate_without_ai_and_say_when_they_cannot() {
        let store = Store::open_in_memory().unwrap();
        let crew = crate::crew::RuleCrew;
        let s = Settings::usa_default();
        let t = translate_for_bench(
            &store,
            &crew,
            &pw_fx::NoCatalog,
            "rank(-ts_delta(close, 5))",
            &s,
            false,
        )
        .await;
        assert_eq!(t.by.as_deref(), Some("rules"));
        assert!(t.report.as_ref().is_some_and(PyReport::is_simulatable), "{t:?}");
        assert_eq!(t.lookback, 6);
        let g = translate_for_bench(
            &store,
            &crew,
            &pw_fx::NoCatalog,
            "ts_triple_corr(close, volume, returns, 10)",
            &s,
            false,
        )
        .await;
        assert!(g.code.is_none());
        assert!(
            g.ai_error
                .as_deref()
                .unwrap_or_default()
                .contains("no AI provider"),
            "{g:?}"
        );
        assert!(worked_example()["python"].as_str().unwrap().contains("@alpha"));
    }

    #[tokio::test]
    async fn drafts_come_from_matrix_fields_only_and_pass_the_checks() {
        let store = Store::open_in_memory().unwrap();
        let crew = crate::crew::RuleCrew;
        let s = Settings::usa_default();
        let fields = vec![
            "close".to_string(),
            "volume".to_string(),
            "close".to_string(),
            "bad name".to_string(),
        ];
        let g = generate_for_bench(&store, &crew, &pw_fx::NoCatalog, &fields, &s, 6, 1, false).await;
        assert_eq!(g.fields, ["close", "volume"]);
        assert_eq!(g.skipped.len(), 1, "{g:?}");
        assert!(!g.drafts.is_empty() && g.drafts.len() <= 6);
        assert!(
            g.drafts
                .iter()
                .all(|d| d.by == "rules" && d.report.is_simulatable())
        );
        assert!(g.ai_error.is_none());
        let asked = generate_for_bench(&store, &crew, &pw_fx::NoCatalog, &fields, &s, 40, 1, true).await;
        assert!(asked.drafts.len() <= MAX_DRAFTS);
        assert!(
            asked
                .ai_error
                .as_deref()
                .unwrap_or_default()
                .contains("no AI provider")
        );
        let none = generate_for_bench(&store, &crew, &pw_fx::NoCatalog, &[], &s, 3, 1, false).await;
        assert!(none.drafts.is_empty() && none.ai_error.is_some());
    }
}

// ── Research batches (the operator kit's research loop) ──────────────────────────────────────

/// What a batch is made from.
#[derive(Debug, Clone, PartialEq, serde::Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PyBatchRequest {
    /// The scope and the settings each alpha starts from (made Python here).
    pub settings: Option<Settings>,
    /// Matrix fields to fill the ideas with.
    pub fields: Vec<String>,
    /// Directions: reversion, momentum, volume, volatility, value, quality, growth, analyst,
    /// sentiment, model, ml, explore.
    pub directions: Vec<String>,
    /// Your own ideas: `X`, `Y`, `Z` are filled from the fields; real field names work too.
    pub expressions: Vec<String>,
    /// An operator grid: starts (`X`, `X / Y`) through one choice per layer (`rank(_)`, `-_`).
    pub compose_starts: Vec<String>,
    pub compose_layers: Vec<Vec<String>>,
    /// Trials to refine: their best results become the next round.
    pub refine_trials: Vec<String>,
    /// How many new alphas (at most 500).
    pub count: usize,
    pub prep: pw_pyalpha::kit::PrepMode,
    /// Split-adjust per-share and share-count fields. Off by default: it reads `adjfactor`, a
    /// field you did not choose, so an alpha reads only your fields and the groups you name.
    pub split_adjust: bool,
    /// Operators (BRAIN names) or categories never to use.
    pub blocked: Vec<String>,
    /// Settings to spread over the alphas (empty: each idea's usual, else the starting settings).
    pub neutralizations: Vec<String>,
    pub decays: Vec<u32>,
}

impl Default for PyBatchRequest {
    fn default() -> Self {
        Self {
            settings: None,
            fields: Vec::new(),
            directions: Vec::new(),
            expressions: Vec::new(),
            compose_starts: Vec::new(),
            compose_layers: Vec::new(),
            refine_trials: Vec::new(),
            count: 20,
            prep: pw_pyalpha::kit::PrepMode::Auto,
            split_adjust: false,
            blocked: Vec::new(),
            neutralizations: Vec::new(),
            decays: Vec::new(),
        }
    }
}

/// One alpha of a batch, compiled and checked.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyBatchItem {
    /// The Fast Expression it was compiled from, fields filled in.
    pub expression: String,
    pub code: String,
    pub lookback: u32,
    pub fields: Vec<String>,
    pub operators: Vec<String>,
    pub why: String,
    pub origin: String,
    /// Python settings to simulate it with (its lookback set).
    pub settings: Settings,
    pub report: PyReport,
    pub warnings: Vec<String>,
}

/// A batch.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyBatch {
    pub items: Vec<PyBatchItem>,
    /// Why fewer than asked, or what was left out.
    pub notes: Vec<String>,
}

/// Builds a batch: ideas from the directions, your expressions, the grid and the refinements,
/// filled with the fields, compiled, checked, and never one simulated before.
pub fn batch(
    store: &Store,
    catalog: &(dyn pw_fx::Catalog + Sync),
    req: &PyBatchRequest,
) -> Result<PyBatch, String> {
    use pw_pyalpha::kit::{self, FieldPrep};
    use pw_pyalpha::recipes::{self, Idea, PoolField};
    let mut base = req.settings.clone().ok_or("choose the scope the alphas run in")?;
    if base.region.eq_ignore_ascii_case("GLB") {
        return Err("BRAIN does not run Python alphas in GLB".into());
    }
    base.language = "PYTHON".into();
    base.fit_language(false);
    let want = req.count.clamp(1, 500);
    let mut notes = Vec::new();
    // The fields, with their kinds from their datasets' categories.
    let scope = scope_fields(store, &base);
    let mut pool: Vec<PoolField> = Vec::new();
    for f in req.fields.iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
        let known = scope.iter().find(|p| p.id.eq_ignore_ascii_case(f));
        if let Some(p) = known
            && !p.kind.eq_ignore_ascii_case("MATRIX")
            && !p.kind.eq_ignore_ascii_case("GROUP")
        {
            notes.push(format!(
                "{f} left out: a {} field (Python alphas read matrix and group fields)",
                p.kind
            ));
            continue;
        }
        let id = known.map_or(f.to_string(), |p| p.id.clone());
        let mut prep = FieldPrep::infer(&id, known.and_then(|p| p.category.as_deref()));
        if known.is_some_and(|p| p.kind.eq_ignore_ascii_case("GROUP")) {
            prep.kind = pw_pyalpha::kit::PrepKind::Group;
        }
        if !pool.iter().any(|x| x.id == id) {
            pool.push(PoolField {
                underutilized: None,
                dataset_underutilized: None,
                id,
                kind: prep.kind,
                user_count: known.and_then(|p| p.user_count),
            });
        }
    }
    // The scope's own group fields, for ideas that group (`G`): Python alphas read them as labels.
    for g in ["industry", "subindustry", "sector"] {
        if !pool.iter().any(|x| x.id == g)
            && scope
                .iter()
                .any(|p| p.id == g && p.kind.eq_ignore_ascii_case("GROUP"))
        {
            pool.push(PoolField {
                underutilized: None,
                dataset_underutilized: None,
                id: g.to_string(),
                kind: pw_pyalpha::kit::PrepKind::Group,
                user_count: None,
            });
        }
    }
    let categories: std::collections::HashMap<String, Option<String>> =
        scope.iter().map(|p| (p.id.clone(), p.category.clone())).collect();
    // The ideas.
    let mut ideas: Vec<Idea> = Vec::new();
    for d in &req.directions {
        match recipes::direction_ideas(d) {
            Some(i) => ideas.extend(i),
            None => notes.push(format!("no direction called {d}")),
        }
    }
    for e in req.expressions.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
        ideas.push(Idea {
            expr: e.to_string(),
            roles: Vec::new(),
            why: "your idea".into(),
            origin: "yours".into(),
            decay: None,
            neutralization: None,
        });
    }
    if !req.compose_starts.is_empty() {
        for e in recipes::compose(&req.compose_starts, &req.compose_layers) {
            ideas.push(Idea {
                expr: e,
                roles: Vec::new(),
                why: "operator grid".into(),
                origin: "compose".into(),
                decay: None,
                neutralization: None,
            });
        }
    }
    if !req.refine_trials.is_empty() {
        let mut results = Vec::new();
        for id in &req.refine_trials {
            let Ok(t) = store.trial(id) else { continue };
            let Ok(Some(code)) = store.expression_text(&t.expression_id) else {
                continue;
            };
            let Some(resolved) = pw_pyalpha::stated_resolved(&code) else {
                continue;
            };
            let alpha = t.alpha_id.as_deref().and_then(|a| store.alpha(a).ok());
            let is = alpha.as_ref().and_then(|a| a.in_sample.as_ref());
            results.push(recipes::Result {
                resolved,
                sharpe: is.and_then(|s| s.sharpe),
                turnover: is.and_then(|s| s.turnover),
            });
        }
        if results.is_empty() {
            notes.push("none of the trials to refine has a result and its expression yet".into());
        }
        ideas.extend(recipes::refine(&results, 5, 0.5));
    }
    if ideas.is_empty() {
        return Err("choose at least one direction, idea, grid or result to refine".into());
    }
    let blocked: Vec<String> = req
        .blocked
        .iter()
        .map(|b| b.trim().to_ascii_lowercase())
        .collect();
    let allowed = |name: &str, category: &str| {
        !blocked
            .iter()
            .any(|b| b == &name.to_ascii_lowercase() || b == &category.to_ascii_lowercase())
    };
    let prep_mode = req.prep;
    let split_adjust = req.split_adjust;
    let groups: Vec<String> = pool
        .iter()
        .filter(|f| f.kind == pw_pyalpha::kit::PrepKind::Group)
        .map(|f| f.id.clone())
        .collect();
    let prep = |id: &str| -> Vec<String> {
        if groups.iter().any(|g| g == id) {
            return Vec::new();
        }
        FieldPrep::infer(id, categories.get(id).and_then(|c| c.as_deref())).steps(prep_mode, split_adjust)
    };
    // The settings each alpha gets, spread across them in turn.
    let mut grid: Vec<(Option<String>, Option<u32>)> = Vec::new();
    for n in if req.neutralizations.is_empty() {
        vec![None]
    } else {
        req.neutralizations.iter().cloned().map(Some).collect()
    } {
        for d in if req.decays.is_empty() {
            vec![None]
        } else {
            req.decays.iter().copied().map(Some).collect()
        } {
            grid.push((n.clone(), d));
        }
    }
    // The field-kind check runs against this scope's own kinds, which the pool already settled: a
    // field this scope lists as MATRIX is matrix here even when its stored global type is wrong.
    // The global compiler catalog uses that global type, so it can disagree with the pool and
    // wrongly reject every candidate with PY0009 ("Python alphas take matrix fields only").
    let mut field_check = pw_fx::MemoryCatalog::default();
    for pf in &pool {
        field_check.add_field(pw_fx::FieldInfo {
            id: pf.id.clone(),
            kind: if pf.kind == pw_pyalpha::kit::PrepKind::Group {
                pw_fx::FieldKind::Group
            } else {
                pw_fx::FieldKind::Matrix
            },
            dataset: None,
            category: None,
        });
    }
    let mut seen_code = std::collections::HashSet::new();
    let mut items: Vec<PyBatchItem> = Vec::new();
    let mut failed = 0usize;
    let mut repeats = 0usize;
    // The first real reason a candidate was dropped, so "0 of N made" is never a dead end.
    let mut first_problem: Option<String> = None;
    let mut keep = |c: &recipes::Candidate| -> bool {
        let opts = kit::Options {
            bindings: c.bindings.iter().cloned().collect(),
            prep: &prep,
            allowed: &allowed,
            ..kit::Options::default()
        };
        let compiled = match kit::compile(&c.expr, &opts) {
            Ok(x) => x,
            Err(e) => {
                failed += 1;
                if first_problem.is_none() {
                    first_problem = Some(format!("one did not compile: {e}"));
                }
                return false;
            }
        };
        if !seen_code.insert(compiled.resolved.replace(' ', "")) {
            return false;
        }
        let report = pw_pyalpha::check(&compiled.code, &field_check);
        if !report.is_simulatable() {
            failed += 1;
            if first_problem.is_none() {
                first_problem = report
                    .diagnostics
                    .iter()
                    .find(|d| d.severity == pw_pyalpha::Severity::Error)
                    .map(|d| format!("one did not pass the checks: {}", d.message));
            }
            return false;
        }
        let (n, d) = grid[items.len() % grid.len()].clone();
        let mut s = base.clone();
        if let Some(n) = n.or_else(|| {
            req.neutralizations
                .is_empty()
                .then(|| c.neutralization.clone())
                .flatten()
        }) {
            s.neutralization = n;
        }
        if let Some(d) = d.or(if req.decays.is_empty() { c.decay } else { None }) {
            s.decay = d;
        }
        s.extra.insert("lookback".into(), json!(compiled.lookback.max(1)));
        let probe = crate::race::ManualRequest {
            expression: compiled.code.clone(),
            settings: s.clone(),
            label: None,
            hypothesis_id: None,
            kind: pw_brain::SimulationKind::Regular,
            selection: None,
            combo: None,
        };
        // Never one simulated before (same code, same settings).
        if crate::race::preflight(store, catalog, &probe).is_ok_and(|p| p.duplicate.is_some()) {
            repeats += 1;
            return false;
        }
        items.push(PyBatchItem {
            expression: compiled.resolved,
            code: compiled.code,
            lookback: compiled.lookback.max(1),
            fields: compiled.fields,
            operators: compiled.operators,
            why: c.why.clone(),
            origin: c.origin.clone(),
            settings: s,
            report,
            warnings: compiled.warnings,
        });
        true
    };
    let picked = recipes::candidates(&ideas, &pool, want, &mut keep);
    if picked.len() < want {
        let mut msg = format!(
            "{} of {want} made: the ideas and fields ran out ({failed} did not compile or pass the checks, {repeats} were simulated before)",
            picked.len()
        );
        if let Some(p) = &first_problem {
            msg.push_str(". ");
            msg.push_str(p);
        }
        notes.push(msg);
    }
    if pool.is_empty()
        && ideas
            .iter()
            .any(|i| !pw_pyalpha::kit::placeholders(&i.expr).is_empty())
    {
        notes.push("no fields chosen: only ideas naming their own fields could be made".into());
    }
    Ok(PyBatch { items, notes })
}

/// The operator kit, for the bench: its directions with their ideas, and its operators.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyKit {
    pub directions: Vec<PyDirection>,
    /// `[name, category, usage, what it does]`.
    pub operators: Vec<[String; 4]>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyDirection {
    pub name: String,
    pub about: String,
    pub decay: u32,
    pub neutralization: String,
    /// `[expression, why]`.
    pub ideas: Vec<[String; 2]>,
}

pub fn kit() -> PyKit {
    let lib = pw_pyalpha::kit::library();
    let mut operators: Vec<[String; 4]> = lib
        .operators()
        .into_iter()
        .filter(|o| !crate::opref::blacklisted(&o.fe_name))
        .map(|o| [o.fe_name.clone(), o.category.clone(), o.usage(), o.doc.clone()])
        .collect();
    for (name, params, defaults, doc) in pw_pyalpha::kit::STATEFUL {
        if crate::opref::blacklisted(name) {
            continue;
        }
        let usage = params
            .iter()
            .map(|p| match defaults.iter().find(|(k, _)| k == p) {
                Some((_, d)) => format!("{p}={d}"),
                None => (*p).to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ");
        operators.push([
            (*name).into(),
            "stateful".into(),
            format!("{name}({usage})"),
            (*doc).into(),
        ]);
    }
    PyKit {
        directions: pw_pyalpha::recipes::DIRECTIONS
            .iter()
            .map(|d| PyDirection {
                name: d.name.into(),
                about: d.about.into(),
                decay: d.decay,
                neutralization: d.neutralization.into(),
                ideas: d
                    .ideas
                    .iter()
                    .map(|(e, _, w)| [(*e).into(), (*w).into()])
                    .collect(),
            })
            .collect(),
        operators,
    }
}

#[cfg(test)]
mod field_tests {
    use super::foreign_field;

    #[test]
    fn drafts_may_read_only_your_fields_and_known_groups() {
        let chosen = vec!["close".to_string(), "eps".to_string()];
        let ok = "@alpha(data=[\"close\", \"eps\", \"industry\"], store=[])\ndef a(data, store):\n    x = data.close[-1] / data.eps[-1]\n    x[~data.universe[-1].astype(bool)] = np.nan\n    return x";
        assert_eq!(foreign_field(ok, &chosen), None);
        let adj = "@alpha(data=[\"close\", \"adjfactor\"], store=[])\ndef a(data, store):\n    return data.close[-1] * data.adjfactor[-1]";
        assert_eq!(foreign_field(adj, &chosen).as_deref(), Some("adjfactor"));
        let other = "@alpha(data=[\"close\"], store=[])\ndef a(data, store):\n    return data.close[-1] + data.volume[-1]";
        assert_eq!(foreign_field(other, &chosen).as_deref(), Some("volume"));
        // `metadata.x` and `data.close.shape` are not fields.
        assert_eq!(foreign_field("metadata.foo + data.close.shape[0]", &chosen), None);
    }
}
