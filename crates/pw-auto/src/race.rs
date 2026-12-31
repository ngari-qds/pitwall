//! Race Control (roadmap Phase 4): simulations you start from the Workbench, and the submit flow.
//!
//! A Workbench simulation goes through the same crash-safe queue as the campaigns' (4.2), after a
//! pre-flight that compiles the expression, checks the settings against what the account is offered
//! and looks for the same request already simulated (4.3: an existing result is reused at no cost).
//!
//! Submitting is never automatic (4.7): BRAIN's checks, self-correlation, production correlation
//! (consultants) and merged performance are fetched and recorded step by step, and [`submit`] runs
//! only on a person's click once the review is complete.

use std::time::{Duration, Instant};

use pw_brain::{
    BrainError, Fetch, Settings, SimulationKind, SimulationRequest, canonical_settings, fingerprint,
};
use pw_fx::{Catalog, CheckOptions};
use pw_session::{SessionError, SessionManager};
use pw_store::Store;
use pw_store::catalog::ScopeKey;
use pw_store::ledger::{NewExpression, NewTrial, Origin, TrialKind};
use pw_store::race::{ReviewRecord, ReviewStep};
use pw_store::waivers::Waiver;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::driver::MANUAL_PRIORITY;

/// Self-correlation at or above this blocks submission (BRAIN's own rule for most accounts).
pub const MAX_SELF_CORRELATION: f64 = 0.7;
/// The most simulations one action queues at once (the Workbench, Invent, templates, the
/// SuperAlpha lab); more are queued by acting again.
pub const MAX_QUEUED_AT_ONCE: usize = 10_000;
/// How long one review step waits for BRAIN to finish computing before reporting "not ready".
const STEP_WAIT: Duration = Duration::from_secs(45);
/// BRAIN's submission check computes self- and production correlation, which can take minutes:
/// it is followed (as BRAIN asks, by its Retry-After) until every check has a verdict.
const CHECK_WAIT: Duration = Duration::from_secs(600);

#[derive(Debug, thiserror::Error)]
pub enum RaceError {
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error(transparent)]
    Store(#[from] pw_store::StoreError),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, RaceError>;

/// One simulation to start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualRequest {
    /// A regular alpha's expression (empty for a SuperAlpha).
    #[serde(default)]
    pub expression: String,
    pub settings: Settings,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub hypothesis_id: Option<String>,
    /// A regular alpha, or a SuperAlpha (a selection expression and a combo expression).
    #[serde(default)]
    pub kind: SimulationKind,
    #[serde(default)]
    pub selection: Option<String>,
    #[serde(default)]
    pub combo: Option<String>,
}

impl ManualRequest {
    /// What the request simulates, as one text (a SuperAlpha's two expressions labelled).
    pub fn display(&self) -> String {
        match self.kind {
            SimulationKind::Regular => self.expression.clone(),
            SimulationKind::Super => format!(
                "selection: {}\ncombo: {}",
                self.selection.as_deref().unwrap_or("").trim(),
                self.combo.as_deref().unwrap_or("").trim()
            ),
        }
    }
}

/// One expression of a request, checked in its own scope.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartCheck {
    /// `regular`, `selection` or `combo`.
    pub part: String,
    pub simulatable: bool,
    pub errors: usize,
    pub warnings: usize,
    pub first_error: Option<String>,
}

/// A request compiled: its parts, and the hashes that identify it.
pub(crate) struct Compiled {
    pub(crate) parts: Vec<PartCheck>,
    pub(crate) simulatable: bool,
    errors: usize,
    warnings: usize,
    pub(crate) canonical_hash: Option<String>,
    pub(crate) family_hash: Option<String>,
    canonical_text: String,
    pub(crate) request_hash: Option<String>,
    structure: Option<pw_fx::Structure>,
    analysis: Option<pw_fx::Analysis>,
}

pub(crate) fn check_part(
    part: &str,
    source: &str,
    scope: pw_fx::Scope,
    catalog: &dyn Catalog,
) -> (PartCheck, pw_fx::Report) {
    let options = CheckOptions {
        scope,
        ..CheckOptions::default()
    };
    let report = pw_fx::check(source, catalog, &options);
    let count = |sev: pw_fx::Severity| report.diagnostics.iter().filter(|d| d.severity == sev).count();
    let scope_problem = crate::superalpha::scope_problem(source, scope, &report);
    let first_error = if source.trim().is_empty() {
        Some(format!("the {part} expression is empty"))
    } else {
        report
            .diagnostics
            .iter()
            .find(|d| d.severity == pw_fx::Severity::Error)
            .map(|d| format!("{part}: {}: {}", d.code, d.message))
            .or_else(|| scope_problem.clone())
    };
    (
        PartCheck {
            part: part.into(),
            simulatable: report.is_simulatable() && !source.trim().is_empty() && scope_problem.is_none(),
            errors: count(pw_fx::Severity::Error) + usize::from(scope_problem.is_some()),
            warnings: count(pw_fx::Severity::Warning),
            first_error,
        },
        report,
    )
}

/// Compiles a request: a regular alpha's expression, or a SuperAlpha's selection and combo, each
/// in its own scope (their operators and properties differ from a regular alpha's).
pub(crate) fn compile(req: &ManualRequest, catalog: &dyn Catalog) -> Compiled {
    match req.kind {
        SimulationKind::Regular if is_python(req) => compile_python(req, catalog),
        SimulationKind::Regular => {
            let (part, report) = check_part("regular", &req.expression, pw_fx::Scope::Regular, catalog);
            let request_hash = report
                .canonical
                .as_ref()
                .map(|c| fingerprint(SimulationKind::Regular, &[&c.hash], &req.settings));
            Compiled {
                simulatable: part.simulatable,
                errors: part.errors,
                warnings: part.warnings,
                canonical_hash: report.canonical.as_ref().map(|c| c.hash.clone()),
                family_hash: report.canonical.as_ref().map(|c| c.family_hash.clone()),
                canonical_text: report
                    .canonical
                    .as_ref()
                    .map(|c| c.text.clone())
                    .unwrap_or_default(),
                request_hash,
                structure: report.analysis.as_ref().and_then(|a| a.classification.structure),
                analysis: report.analysis,
                parts: vec![part],
            }
        }
        SimulationKind::Super => {
            let sel = req.selection.clone().unwrap_or_default();
            let combo = req.combo.clone().unwrap_or_default();
            let (sp, sr) = check_part("selection", &sel, pw_fx::Scope::Selection, catalog);
            let (cp, cr) = check_part("combo", &combo, pw_fx::Scope::Combo, catalog);
            let both = sr.canonical.as_ref().zip(cr.canonical.as_ref());
            Compiled {
                simulatable: sp.simulatable && cp.simulatable,
                errors: sp.errors + cp.errors,
                warnings: sp.warnings + cp.warnings,
                canonical_hash: both.map(|(s, c)| format!("super:{}:{}", s.hash, c.hash)),
                family_hash: both.map(|(s, c)| format!("super:{}:{}", s.family_hash, c.family_hash)),
                canonical_text: both
                    .map(|(s, c)| format!("(super (selection {}) (combo {}))", s.text, c.text))
                    .unwrap_or_default(),
                request_hash: both
                    .map(|(s, c)| fingerprint(SimulationKind::Super, &[&s.hash, &c.hash], &req.settings)),
                structure: None,
                analysis: None,
                parts: vec![sp, cp],
            }
        }
    }
}

/// What stopping running simulations did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StopReport {
    /// Jobs (one request to BRAIN each, up to ten simulations) stopped here.
    pub stopped: usize,
    /// Of those, the ones BRAIN confirmed it cancelled; the others it may still finish.
    pub cancelled_on_brain: usize,
    /// New simulations wait until then (ms) while BRAIN frees the slots.
    pub hold_until: Option<i64>,
}

/// Stops simulations BRAIN is running: each is cancelled on BRAIN where it allows it, no longer
/// followed here either way, and new sends wait two minutes so the slots are really free before
/// anything else goes out. `job_ids` empty stops every running one.
pub async fn stop_running(session: &SessionManager, store: &Store, job_ids: &[String]) -> Result<StopReport> {
    let running: Vec<pw_store::queue::Job> = store
        .jobs(&["sending", "sent"], 10_000)?
        .into_iter()
        .filter(|j| job_ids.is_empty() || job_ids.contains(&j.id))
        .collect();
    let mut report = StopReport {
        stopped: 0,
        cancelled_on_brain: 0,
        hold_until: None,
    };
    for job in running {
        let confirmed = match job.location_url.as_deref().and_then(|u| url::Url::parse(u).ok()) {
            Some(loc) => session
                .run(|c| {
                    let loc = loc.clone();
                    async move { c.cancel_simulation(&loc).await }
                })
                .await
                .unwrap_or(false),
            None => false,
        };
        let note = if confirmed {
            "stopped by you; BRAIN cancelled it"
        } else {
            "stopped by you; BRAIN may still finish it (the result is not read)"
        };
        if store.stop_job(&job.id, note).is_ok() {
            report.stopped += 1;
            report.cancelled_on_brain += usize::from(confirmed);
        }
    }
    if report.stopped > 0 {
        let until = pw_store::now_ms() + pw_store::queue::STOP_HOLD_MS;
        store.hold_sends(until)?;
        report.hold_until = Some(until);
    }
    Ok(report)
}

/// A request whose code is a Python alpha: asked for as `PYTHON` and not a Fast Expression.
pub fn is_python(req: &ManualRequest) -> bool {
    req.kind == SimulationKind::Regular
        && req.settings.language.eq_ignore_ascii_case("PYTHON")
        && pw_fx::canonical(&req.expression).is_none()
}

/// A Python alpha's `lookback` setting: the one given, else the one its code states
/// (`# lookback: N` from the compiler, `LOOKBACK_DAYS = N` from the drafts), else none.
pub fn python_lookback(req: &ManualRequest) -> Option<u32> {
    req.settings
        .extra
        .get("lookback")
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        })
        .map(|v| v as u32)
        .or_else(|| pw_pyalpha::stated_lookback(&req.expression))
}

/// Why a Python request is not sent: BRAIN does not run Python alphas in GLB, a SuperAlpha is never
/// written in Python, and a Python alpha needs its lookback (the days of history it reads).
pub fn python_problems(req: &ManualRequest) -> Vec<String> {
    let mut p = Vec::new();
    if !req.settings.language.eq_ignore_ascii_case("PYTHON") {
        return p;
    }
    if req.kind == SimulationKind::Super {
        p.push("a SuperAlpha is written in Fast Expressions, not Python".into());
    } else if is_python(req) {
        if req.settings.region.eq_ignore_ascii_case("GLB") {
            p.push("BRAIN does not run Python alphas in GLB".into());
        }
        match python_lookback(req) {
            None => p.push("set the lookback: the days of history the Python alpha reads".into()),
            Some(0) => p.push("the lookback must be at least 1 day".into()),
            Some(_) => {}
        }
    }
    p
}

fn sha(text: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(text.as_bytes()))
}

/// A Python alpha checked by BRAIN's documented rules (`pw-pyalpha`), identified by its code's
/// tokens so a cosmetic edit is not a new alpha.
fn compile_python(req: &ManualRequest, catalog: &dyn Catalog) -> Compiled {
    let report = pw_pyalpha::check(&req.expression, catalog);
    let count = |sev: pw_pyalpha::Severity| report.diagnostics.iter().filter(|d| d.severity == sev).count();
    let simulatable = report.is_simulatable() && !req.expression.trim().is_empty();
    let first_error = report
        .diagnostics
        .iter()
        .find(|d| d.severity == pw_pyalpha::Severity::Error)
        .map(|d| format!("python: {}: line {}: {}", d.code, d.line, d.message));
    let text = pw_pyalpha::canonical_text(&req.expression, true);
    let canonical_hash = text.as_ref().map(|t| format!("py:{}", sha(t)));
    let family_hash = pw_pyalpha::canonical_text(&req.expression, false).map(|t| format!("py:{}", sha(&t)));
    Compiled {
        simulatable,
        errors: count(pw_pyalpha::Severity::Error),
        warnings: count(pw_pyalpha::Severity::Warning),
        request_hash: canonical_hash
            .as_ref()
            .map(|h| fingerprint(SimulationKind::Regular, &[h], &req.settings)),
        canonical_hash,
        family_hash,
        canonical_text: text.unwrap_or_default(),
        structure: None,
        analysis: None,
        parts: vec![PartCheck {
            part: "python".into(),
            simulatable,
            errors: count(pw_pyalpha::Severity::Error),
            warnings: count(pw_pyalpha::Severity::Warning),
            first_error,
        }],
    }
}

/// The same request was simulated before.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "kind")]
pub enum Duplicate {
    /// A trial in Pitwall's ledger (yours, a campaign's or a probe's).
    Trial {
        trial_id: String,
        state: String,
        alpha_id: Option<String>,
    },
    /// An alpha you made elsewhere (for example on the website), from the mirror.
    Mirrored { alpha_id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preflight {
    pub kind: SimulationKind,
    /// Each expression checked in its own scope (one for a regular alpha, selection and combo
    /// for a SuperAlpha).
    pub parts: Vec<PartCheck>,
    pub simulatable: bool,
    pub errors: usize,
    pub warnings: usize,
    pub canonical_hash: Option<String>,
    pub family_hash: Option<String>,
    pub request_hash: Option<String>,
    pub structure: Option<pw_fx::Structure>,
    /// Problems with the settings for this account (scope not offered, value out of range…).
    pub settings_problems: Vec<String>,
    pub duplicate: Option<Duplicate>,
    /// Trials already spent on this expression family (they count against its deflated Sharpe).
    pub family_trials: usize,
    /// Simulations this would cost (0 when an existing result is reused).
    pub cost: u32,
    /// The hypothesis the simulation is filed under, with its budget.
    pub hypothesis: Option<HypothesisBudget>,
    /// The text that goes to BRAIN when it differs from what was written: every keyword parameter
    /// written out with its default (one entry per part, in order).
    #[serde(default)]
    pub sent_as: Vec<String>,
    /// Where the expression pairs data with an operator that does not suit it (a flag regressed,
    /// a 5-day change of a quarterly figure, `log` of a change), from the fields' profiles.
    #[serde(default)]
    pub meaning: Vec<crate::profiles::Finding>,
    /// The nearest form that makes sense, when Pitwall can write one.
    #[serde(default)]
    pub sensible: Option<String>,
    /// A submitted alpha this nearly copies (the same expression with other numbers, in the same
    /// region and delay): BRAIN will very likely refuse it for self-correlation after simulating.
    #[serde(default)]
    pub near_submitted: Option<crate::similar::NearSubmitted>,
}

/// What the expression's operators make of its fields, in this scope (see [`crate::profiles`]).
fn meaning_of(
    store: &Store,
    catalog: &dyn Catalog,
    req: &ManualRequest,
) -> (Vec<crate::profiles::Finding>, Option<String>) {
    if req.kind != SimulationKind::Regular {
        return (Vec::new(), None);
    }
    let report = pw_fx::check(&req.expression, catalog, &pw_fx::CheckOptions::default());
    let Some(analysis) = report.analysis else {
        return (Vec::new(), None);
    };
    let scope = pw_store::catalog::ScopeKey::new(
        &req.settings.instrument_type,
        &req.settings.region,
        req.settings.delay,
        &req.settings.universe,
    );
    let categories = store.dataset_categories().unwrap_or_default();
    let fields: Vec<pw_store::catalog::PoolField> = analysis
        .fields
        .iter()
        .filter_map(|f| store.field_in_scope(&f.name, &scope).ok().flatten())
        .map(|f| pw_store::catalog::PoolField {
            underutilized: None,
            dataset_underutilized: None,
            category: f.dataset_id.as_ref().and_then(|d| categories.get(d).cloned()),
            id: f.id,
            kind: f.kind,
            description: f.description,
            dataset_id: f.dataset_id,
            coverage: f.coverage,
            user_count: f.user_count,
            alpha_count: f.alpha_count,
            value_score: None,
        })
        .collect();
    if fields.is_empty() {
        return (Vec::new(), None);
    }
    let profiles = crate::profiles::profiles(fields.iter(), &crate::profiles::load_overrides(store));
    let ops: std::collections::HashMap<String, crate::profiles::OpProfile> = analysis
        .calls
        .keys()
        .filter_map(|n| catalog.operator(n))
        .map(|o| (o.name.clone(), crate::profiles::op_profile(&o)))
        .collect();
    let findings = crate::profiles::review(&req.expression, &ops, &profiles);
    let repaired = crate::profiles::repair(&req.expression, &ops, &profiles);
    let sensible = (repaired.expression != req.expression).then_some(repaired.expression);
    (findings, sensible)
}

/// Where a simulation's hypothesis stands.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HypothesisBudget {
    pub id: String,
    pub title: String,
    pub status: String,
    pub sealed: bool,
    pub unsealed: bool,
    /// Trials that reached BRAIN so far.
    pub used: u32,
    pub budget: Option<u32>,
    /// Why it takes no new trials (parked, killed, graduated), if so.
    pub refused: Option<String>,
}

/// The hypothesis a request names, and whether it takes new trials.
pub fn hypothesis_budget(store: &Store, id: &str) -> Result<HypothesisBudget> {
    let h = store.hypothesis(id)?;
    let used = store.hypothesis_trial_counts(id)?.total;
    let status = h.status.as_str();
    Ok(HypothesisBudget {
        id: h.id.clone(),
        title: h.draft.title.clone(),
        status: status.into(),
        sealed: h.sealed_at.is_some(),
        unsealed: h.unsealed_at.is_some(),
        used,
        budget: h.draft.budget_sims,
        refused: matches!(status, "parked" | "killed" | "graduated")
            .then(|| format!("“{}” is {status}; it takes no new trials", h.draft.title)),
    })
}

/// What happened to one request.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Queued {
    pub expression: String,
    pub trial_id: Option<String>,
    pub job_id: Option<String>,
    /// An existing result that was reused instead of simulating again.
    pub reused: Option<Duplicate>,
    pub error: Option<String>,
}

/// Settings problems for this account, from its settings description (`OPTIONS /simulations`).
/// Nothing is refused before the account's access is known.
pub fn settings_problems(store: &Store, s: &Settings) -> Result<Vec<String>> {
    settings_problems_for(store, s, SimulationKind::Regular)
}

/// [`settings_problems`] for an alpha type (a SuperAlpha's selection settings are checked too).
pub fn settings_problems_for(store: &Store, s: &Settings, kind: SimulationKind) -> Result<Vec<String>> {
    let mut p = Vec::new();
    let key = ScopeKey::new(&s.instrument_type, &s.region, s.delay, &s.universe);
    if store.may_use(&key)? == Some(false) {
        p.push(format!("this account may not use {}", key.label()));
        return Ok(p);
    }
    let Some(schema) = store.settings_schema()? else {
        return Ok(p);
    };
    if !schema.alpha_types().contains(&kind) {
        p.push(format!(
            "this account is not offered {} alphas",
            kind.as_str().to_ascii_lowercase()
        ));
        return Ok(p);
    }
    let values = serde_json::to_value(s).unwrap_or(Value::Null);
    for spec in schema.form_for(kind, &s.instrument_type, &s.region, s.delay, Some(&s.universe)) {
        let Some(v) = values.get(&spec.name) else { continue };
        if v.is_null() {
            continue;
        }
        if !spec.choices.is_empty() {
            let text = match v {
                Value::String(t) => t.clone(),
                other => other.to_string(),
            };
            if !spec.choices.iter().any(|c| c.text().eq_ignore_ascii_case(&text)) {
                let offered: Vec<String> = spec.choices.iter().map(pw_brain::Choice::text).collect();
                p.push(format!(
                    "{} {text} is not offered here (choose {})",
                    spec.label,
                    offered.join(", ")
                ));
            }
            continue;
        }
        if let Some(x) = v.as_f64() {
            let bound = |k: &str| spec.extra.get(k).and_then(Value::as_f64);
            if let Some(lo) = bound("minValue").filter(|lo| x < *lo) {
                p.push(format!("{} must be at least {lo}", spec.label));
            }
            if let Some(hi) = bound("maxValue").filter(|hi| x > *hi) {
                p.push(format!("{} must be at most {hi}", spec.label));
            }
        }
    }
    Ok(p)
}

/// Settings for a scope from the account's own options: each asked part where offered, otherwise
/// the first offered choice; a moderate neutralization; every other setting at BRAIN's first
/// offered choice (or its documented default). `overrides` (setting name → value) are applied last
/// and checked by [`settings_problems`].
pub fn settings_for(
    store: &Store,
    instrument_type: Option<&str>,
    region: Option<&str>,
    delay: Option<u8>,
    universe: Option<&str>,
    overrides: &serde_json::Map<String, Value>,
) -> Result<Settings> {
    settings_for_kind(
        store,
        SimulationKind::Regular,
        instrument_type,
        region,
        delay,
        universe,
        overrides,
    )
}

/// [`settings_for`] for an alpha type: a SuperAlpha also gets its selection settings.
pub fn settings_for_kind(
    store: &Store,
    kind: SimulationKind,
    instrument_type: Option<&str>,
    region: Option<&str>,
    delay: Option<u8>,
    universe: Option<&str>,
    overrides: &serde_json::Map<String, Value>,
) -> Result<Settings> {
    let schema = store.settings_schema()?.ok_or_else(|| {
        RaceError::Invalid(
            "Pitwall does not know yet what this account may use: run `pitwall sync access` first".into(),
        )
    })?;
    let pick = |offered: Vec<String>, asked: Option<&str>| -> Option<String> {
        asked
            .and_then(|a| offered.iter().find(|o| o.eq_ignore_ascii_case(a)).cloned())
            .or_else(|| offered.first().cloned())
    };
    let it = pick(schema.instrument_types(), instrument_type)
        .ok_or_else(|| RaceError::Invalid("no instrument type offered".into()))?;
    let region_offered = schema.regions(&it);
    if let Some(r) = region
        && !region_offered.iter().any(|o| o.eq_ignore_ascii_case(r))
    {
        return Err(RaceError::Invalid(format!(
            "this account may not use region {r} (it may use {})",
            region_offered.join(", ")
        )));
    }
    let rg = pick(region_offered, region).ok_or_else(|| RaceError::Invalid("no region offered".into()))?;
    let delays = schema.delays(&it, &rg);
    let d = delay
        .filter(|d| delays.contains(d))
        .or_else(|| delays.first().copied())
        .ok_or_else(|| RaceError::Invalid(format!("no delay offered in {rg}")))?;
    if let Some(asked) = delay
        && asked != d
    {
        return Err(RaceError::Invalid(format!(
            "delay {asked} is not offered in {rg}"
        )));
    }
    let universes = schema.universes(&it, &rg, d);
    if let Some(u) = universe
        && !universes.iter().any(|o| o.eq_ignore_ascii_case(u))
    {
        return Err(RaceError::Invalid(format!(
            "universe {u} is not offered in {rg} delay {d} (choose {})",
            universes.join(", ")
        )));
    }
    let un = pick(universes, universe)
        .ok_or_else(|| RaceError::Invalid(format!("no universe offered in {rg}")))?;
    let mut s = Settings::usa_default();
    s.instrument_type = it.clone();
    s.region = rg.clone();
    s.delay = d;
    s.universe = un.clone();
    let mut v = serde_json::to_value(&s).unwrap_or(Value::Null);
    for spec in schema.form_for(kind, &it, &rg, d, Some(&un)) {
        if ["instrumentType", "region", "delay", "universe"].contains(&spec.name.as_str()) {
            continue;
        }
        if spec.choices.is_empty() {
            // A numeric setting this type needs and the defaults lack (a SuperAlpha's selection
            // limit): BRAIN's default if it gives one, else its lower bound.
            let missing = v.get(&spec.name).is_none_or(Value::is_null);
            let fallback = spec
                .extra
                .get("default")
                .or_else(|| spec.extra.get("minValue"))
                .cloned();
            if missing && let (Some(val), Some(obj)) = (fallback, v.as_object_mut()) {
                obj.insert(spec.name.clone(), val);
            }
            continue;
        }
        let offered: Vec<String> = spec.choices.iter().map(pw_brain::Choice::text).collect();
        let current = v.get(&spec.name).map(|x| match x {
            Value::String(t) => t.clone(),
            other => other.to_string(),
        });
        if current
            .as_ref()
            .is_some_and(|c| offered.iter().any(|o| o.eq_ignore_ascii_case(c)))
            && spec.name != "neutralization"
        {
            continue;
        }
        let choice = if spec.name == "neutralization" {
            let real: Vec<&pw_brain::Choice> = spec.choices.iter().filter(|c| c.text() != "NONE").collect();
            if real.is_empty() {
                spec.choices.first()
            } else {
                Some(real[(real.len() - 1) / 2])
            }
        } else {
            spec.choices.first()
        };
        if let (Some(c), Some(obj)) = (choice, v.as_object_mut()) {
            obj.insert(spec.name.clone(), c.value.clone());
        }
    }
    if let Some(obj) = v.as_object_mut() {
        for (k, val) in overrides {
            obj.insert(k.clone(), val.clone());
        }
    }
    serde_json::from_value(v).map_err(|e| RaceError::Invalid(format!("settings: {e}")))
}

/// A submitted alpha that is the same expression up to its numbers (one family, the same data) in
/// this region and delay: a near copy BRAIN will very likely refuse for self-correlation.
pub fn near_submitted(
    store: &Store,
    expression: &str,
    family_hash: &str,
    settings: &Settings,
) -> Result<Option<crate::similar::NearSubmitted>> {
    let Some(draft) = crate::similar::fingerprint(expression, &pw_fx::NoCatalog) else {
        return Ok(None);
    };
    // The family is the structure with fields and numbers abstracted: of the submitted alphas
    // sharing it, a near copy is one on the same data.
    let hit = store
        .alphas(&pw_store::alphas::AlphaFilter {
            kind: Some("REGULAR".into()),
            region: Some(settings.region.clone()),
            delay: Some(i64::from(settings.delay)),
            status: Some("ACTIVE".into()),
            family_hash: Some(family_hash.to_string()),
            limit: Some(200),
            ..pw_store::alphas::AlphaFilter::default()
        })?
        .into_iter()
        .find(|a| {
            a.code
                .as_deref()
                .and_then(|c| crate::similar::fingerprint(c, &pw_fx::NoCatalog))
                .is_some_and(|f| f.fields == draft.fields)
        });
    Ok(hit.map(|a| crate::similar::NearSubmitted {
        why: format!(
            "the same expression as submitted alpha {}, only its numbers differ: BRAIN will very likely refuse it for self-correlation",
            a.alpha_id
        ),
        alpha_id: a.alpha_id,
        likeness: 1.0,
    }))
}

/// The same request already simulated: in the ledger, or among your mirrored alphas.
pub fn find_duplicate(
    store: &Store,
    canonical_hash: &str,
    request_hash: &str,
    settings: &Settings,
) -> Result<Option<Duplicate>> {
    if let Some(t) = store
        .trials_for_request(request_hash)?
        .into_iter()
        .filter(|t| t.state.as_str() != "failed" && t.state.as_str() != "cancelled")
        .max_by_key(|t| (t.alpha_id.is_some(), t.created_at))
    {
        return Ok(Some(Duplicate::Trial {
            trial_id: t.id,
            state: t.state.as_str().to_string(),
            alpha_id: t.alpha_id,
        }));
    }
    let wanted = canonical_settings(settings);
    for alpha_id in store.alphas_with_canonical_hash(canonical_hash)? {
        if let Ok(a) = store.alpha(&alpha_id)
            && a.settings
                .as_ref()
                .is_some_and(|s| canonical_settings(s) == wanted)
        {
            return Ok(Some(Duplicate::Mirrored { alpha_id }));
        }
    }
    Ok(None)
}

pub fn preflight(store: &Store, catalog: &dyn Catalog, req: &ManualRequest) -> Result<Preflight> {
    let scoped = crate::catalog::ScopedCatalog::new(store, catalog, &req.settings)?;
    let settings = settings_problems_for(store, &req.settings, req.kind)?;
    preflight_scoped(store, &scoped, req, settings)
}

/// A batch with fixed settings can reuse the scoped catalog and its settings checks.
pub(crate) fn preflight_scoped(
    store: &Store,
    scoped: &crate::catalog::ScopedCatalog<'_>,
    req: &ManualRequest,
    mut settings_problems: Vec<String>,
) -> Result<Preflight> {
    let c = compile(req, scoped);
    let full = with_keywords(req.clone(), scoped);
    let sent_as: Vec<String> = [
        (&req.expression, &full.expression),
        (
            req.selection.as_ref().unwrap_or(&String::new()),
            full.selection.as_ref().unwrap_or(&String::new()),
        ),
        (
            req.combo.as_ref().unwrap_or(&String::new()),
            full.combo.as_ref().unwrap_or(&String::new()),
        ),
    ]
    .into_iter()
    .filter(|(was, now)| was != now)
    .map(|(_, now)| now.clone())
    .collect();
    settings_problems.extend(python_problems(req));
    let (meaning, sensible) = meaning_of(store, scoped, req);
    let mut out = Preflight {
        kind: req.kind,
        simulatable: c.simulatable,
        errors: c.errors,
        warnings: c.warnings,
        parts: c.parts.clone(),
        canonical_hash: c.canonical_hash.clone(),
        family_hash: c.family_hash.clone(),
        request_hash: c.request_hash.clone(),
        structure: c.structure,
        settings_problems,
        duplicate: None,
        family_trials: 0,
        cost: 0,
        hypothesis: None,
        sent_as,
        meaning,
        sensible,
        near_submitted: None,
    };
    if let (Some(hash), Some(family), Some(request_hash)) =
        (&c.canonical_hash, &c.family_hash, &c.request_hash)
    {
        out.duplicate = find_duplicate(store, hash, request_hash, &req.settings)?;
        out.family_trials = store.family_trial_counts(family)?.total as usize;
        if req.kind == SimulationKind::Regular && out.duplicate.is_none() {
            out.near_submitted = near_submitted(store, &req.expression, family, &req.settings)?;
        }
    }
    if let Some(id) = &req.hypothesis_id {
        let h = hypothesis_budget(store, id)?;
        if let Some(why) = &h.refused {
            out.settings_problems.push(why.clone());
        }
        out.hypothesis = Some(h);
    }
    out.cost = u32::from(out.simulatable && out.settings_problems.is_empty() && out.duplicate.is_none());
    Ok(out)
}

/// Queues Workbench simulations through the crash-safe journal, ahead of campaign work. Requests
/// that were simulated before reuse the earlier result; ones that fail the pre-flight are reported
/// and not sent. Requests sharing settings go out together (up to ten per multi-simulation).
pub fn queue_manual(
    store: &Store,
    catalog: &dyn Catalog,
    requests: &[ManualRequest],
    allow_repeat: bool,
) -> Result<Vec<Queued>> {
    let linked: Vec<(&ManualRequest, TrialLink)> =
        requests.iter().map(|r| (r, TrialLink::default())).collect();
    queue_linked(store, catalog, &linked, allow_repeat)
}

/// How a queued simulation is recorded in the ledger: a selection trial by default, or a
/// diagnostic linked to the trial it checks.
#[derive(Debug, Clone, PartialEq)]
pub struct TrialLink {
    pub kind: TrialKind,
    /// Who proposed it: you (the default), or the settings advisor for its experiment.
    pub origin: Origin,
    pub parent_trial_id: Option<String>,
    /// Merged into the trial's capsule (for example which robustness instrument ran it).
    pub capsule: Value,
}

impl Default for TrialLink {
    fn default() -> Self {
        Self {
            kind: TrialKind::Selection,
            origin: Origin::Human,
            parent_trial_id: None,
            capsule: Value::Null,
        }
    }
}

/// What identifies a request before it is sent: its canonical hash and request hash, when it
/// compiles. Two requests with the same request hash are the same simulation.
pub fn request_identity(req: &ManualRequest, catalog: &dyn Catalog) -> Option<(String, String)> {
    let c = compile(&fitted(req), catalog);
    if !c.simulatable {
        return None;
    }
    c.canonical_hash.zip(c.request_hash)
}

/// A request with its settings fitted to its language (see [`crate::driver::fit_settings`]), so it
/// is hashed, deduplicated and sent the way BRAIN will run it.
fn fitted(req: &ManualRequest) -> ManualRequest {
    let mut r = req.clone();
    let code: Vec<&str> = [Some(&req.expression), req.selection.as_ref(), req.combo.as_ref()]
        .into_iter()
        .flatten()
        .filter(|c| !c.trim().is_empty())
        .map(String::as_str)
        .collect();
    crate::driver::fit_settings(&mut r.settings, req.kind, &code);
    // A Python alpha goes out with its lookback, read from its code when the form left it out.
    if is_python(&r)
        && !r.settings.extra.contains_key("lookback")
        && let Some(days) = pw_pyalpha::stated_lookback(&r.expression)
    {
        r.settings.extra.insert("lookback".into(), json!(days));
    }
    r
}

/// A request with every keyword parameter written out with its default in each Fast Expression
/// part (`rank(x)` goes out as `rank(x, rate=2)`), the way ACE Studio and BRAIN's own examples
/// write them. The meaning is unchanged and so is the canonical hash (a documented default equals
/// leaving it out); Python code and text that does not parse are left as they are.
pub fn with_keywords(mut req: ManualRequest, catalog: &dyn Catalog) -> ManualRequest {
    if is_python(&req) {
        return req;
    }
    let complete = |text: &mut String| {
        if !text.trim().is_empty()
            && let Some(done) = pw_fx::complete_keywords(text, catalog)
        {
            *text = done;
        }
    };
    complete(&mut req.expression);
    if let Some(s) = req.selection.as_mut() {
        complete(s);
    }
    if let Some(c) = req.combo.as_mut() {
        complete(c);
    }
    req
}

/// The expression row for a compiled request (its canonical and family hashes given).
pub(crate) fn expression_row(
    c: &Compiled,
    hash: String,
    family: String,
    req: &ManualRequest,
) -> NewExpression {
    let a = c.analysis.as_ref();
    NewExpression {
        canonical_hash: hash,
        family_hash: family,
        canonical_text: c.canonical_text.clone(),
        source_text: req.display(),
        fields: a
            .map(|a| a.fields.iter().map(|f| f.name.clone()).collect())
            .unwrap_or_default(),
        operators: a.map(|a| a.calls.keys().cloned().collect()).unwrap_or_default(),
        datasets: a.map(|a| a.datasets.clone()).unwrap_or_default(),
        categories: a.map(|a| a.categories.clone()).unwrap_or_default(),
        operator_count: a.map(|a| a.operator_count as u32).unwrap_or(0),
        field_count: a.map(|a| a.unique_fields_excluding_groups as u32).unwrap_or(0),
        max_lookback: a.and_then(|a| a.max_lookback),
        flags: json!({ "structure": c.structure, "type": req.kind.as_str() }),
    }
}

/// [`queue_manual`] with each request's place in the ledger.
pub fn queue_linked(
    store: &Store,
    catalog: &dyn Catalog,
    requests: &[(&ManualRequest, TrialLink)],
    allow_repeat: bool,
) -> Result<Vec<Queued>> {
    let experiment_id = pw_store::new_id();
    let mut out = Vec::new();
    let mut groups: std::collections::BTreeMap<String, Vec<(usize, SimulationRequest, String)>> =
        Default::default();
    let mut scopes = std::collections::HashMap::new();
    let mut settings_checks = std::collections::HashMap::<_, Vec<String>>::new();
    for (i, (req, link)) in requests.iter().enumerate() {
        let fit = fitted(req);
        let scope = pw_store::catalog::ScopeKey::new(
            &fit.settings.instrument_type,
            &fit.settings.region,
            fit.settings.delay,
            &fit.settings.universe,
        );
        let scoped = match scopes.entry(scope) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(crate::catalog::ScopedCatalog::new(store, catalog, &fit.settings)?)
            }
        };
        // Every operator goes out with its keyword parameters written out, whoever drafted it.
        let req = &with_keywords(fit, scoped);
        let mut q = Queued {
            expression: req.display(),
            trial_id: None,
            job_id: None,
            reused: None,
            error: None,
        };
        let c = compile(req, scoped);
        let (Some(hash), Some(family), Some(request_hash), true) = (
            c.canonical_hash.clone(),
            c.family_hash.clone(),
            c.request_hash.clone(),
            c.simulatable,
        ) else {
            q.error = Some(
                c.parts
                    .iter()
                    .find_map(|p| p.first_error.clone())
                    .map(|e| format!("does not compile: {e}"))
                    .unwrap_or_else(|| "the expression does not compile; see the pre-flight".into()),
            );
            out.push(q);
            continue;
        };
        let key = (req.kind.as_str(), canonical_settings(&req.settings));
        let mut problems = match settings_checks.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.get().clone(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let problems = settings_problems_for(store, &req.settings, req.kind)?;
                entry.insert(problems).clone()
            }
        };
        problems.extend(python_problems(req));
        if let Some(id) = &req.hypothesis_id
            && let Some(why) = hypothesis_budget(store, id)?.refused
        {
            problems.push(why);
        }
        if !problems.is_empty() {
            q.error = Some(problems.join("; "));
            out.push(q);
            continue;
        }
        if !allow_repeat && let Some(d) = find_duplicate(store, &hash, &request_hash, &req.settings)? {
            q.reused = Some(d);
            out.push(q);
            continue;
        }
        let expression_id = store.intern_expression(&expression_row(&c, hash, family, req))?;
        let mut capsule = json!({ "app": env!("CARGO_PKG_VERSION"), "workbench": true, "label": req.label, "type": req.kind.as_str(), "experimentId": experiment_id });
        if let (Some(c), Some(extra)) = (capsule.as_object_mut(), link.capsule.as_object()) {
            c.extend(extra.clone());
        }
        let trial = store.record_trial(&NewTrial {
            hypothesis_id: req.hypothesis_id.clone(),
            expression_id,
            settings_json: canonical_settings(&req.settings),
            request_hash,
            kind: link.kind,
            origin: link.origin,
            parent_trial_id: link.parent_trial_id.clone(),
            negation_of: None,
            capsule,
        })?;
        q.trial_id = Some(trial.clone());
        let body = match req.kind {
            SimulationKind::Regular => {
                SimulationRequest::regular(req.expression.clone(), req.settings.clone())
            }
            SimulationKind::Super => SimulationRequest::superalpha(
                req.selection.clone().unwrap_or_default(),
                req.combo.clone().unwrap_or_default(),
                req.settings.clone(),
            ),
        };
        // A SuperAlpha or a Python alpha goes on its own (BRAIN does not multi-simulate them);
        // regular alphas sharing settings go out together.
        let key = match req.kind {
            SimulationKind::Regular if is_python(req) => {
                format!("{}#{trial}", req.settings.batch_key(SimulationKind::Regular))
            }
            SimulationKind::Regular => {
                req.settings.batch_key(SimulationKind::Regular) + &canonical_settings(&req.settings)
            }
            SimulationKind::Super => format!("{}#{trial}", req.settings.batch_key(SimulationKind::Super)),
        };
        groups.entry(key).or_default().push((i, body, trial));
        out.push(q);
    }
    // In batches of your size (one BRAIN multi-simulation each, ten unless you chose fewer), in a
    // shuffled order: what goes out first is never one operator or one field after another.
    let per = store.batch_size()?.max(1) as usize;
    for (key, mut items) in groups {
        crate::rng::Rng::from_text(&items.iter().map(|(_, _, t)| t.as_str()).collect::<String>())
            .shuffle(&mut items);
        for chunk in items.chunks(per) {
            let trials: Vec<String> = chunk.iter().map(|(_, _, t)| t.clone()).collect();
            let body: Vec<&SimulationRequest> = chunk.iter().map(|(_, r, _)| r).collect();
            let job = store.enqueue(&key, &trials, &json!(body), MANUAL_PRIORITY)?;
            for (_, _, t) in chunk {
                if let Some(q) = out.iter_mut().find(|q| q.trial_id.as_deref() == Some(t)) {
                    q.job_id = Some(job.clone());
                }
            }
        }
    }
    Ok(out)
}

// ── Submit flow ──────────────────────────────────────────────────────────────────────────────────

/// One line of the submit checklist.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChecklistItem {
    /// Stable name of the item, for waivers: `hypothesis`, `holdout`, `checks`, `deflated`,
    /// `plateau`, `ablation`, `selfCorrelation`, `prodCorrelation`, `merged`, `description`,
    /// `bestVersion`.
    pub key: String,
    /// The BRAIN step that fetches it, for items fetched from BRAIN.
    pub step: Option<ReviewStep>,
    pub label: String,
    /// `pass`, `fail`, `warn`, `pending` (not fetched or not run yet) or `skip` (does not apply).
    pub state: String,
    pub detail: String,
    pub fetched_at: Option<i64>,
    pub required: bool,
    /// Whether a written reason may accept it as it is. BRAIN's own checks cannot be waived.
    pub waivable: bool,
    /// The latest waiver, when it was waived.
    pub waiver: Option<Waiver>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub alpha_id: String,
    pub record: ReviewRecord,
    pub checklist: Vec<ChecklistItem>,
    /// True when every required item passes, warns, or is waived: the Submit button may be offered.
    pub ready: bool,
    pub blockers: Vec<String>,
    pub status: Option<String>,
}

/// The deflated Sharpe the checklist asks for (docs/RESEARCH-INTEGRITY.md §7).
pub const MIN_DEFLATED: f64 = 0.95;
/// Power Pool asks for at least this many characters of description.
const MIN_DESCRIPTION: usize = 100;

fn checks_state(v: &Value) -> (String, String) {
    let checks = v.as_array().cloned().unwrap_or_default();
    let fail: Vec<String> = checks
        .iter()
        .filter(|c| {
            c.get("result")
                .and_then(Value::as_str)
                .is_some_and(|r| r.eq_ignore_ascii_case("FAIL"))
        })
        .filter_map(|c| c.get("name").and_then(Value::as_str).map(String::from))
        .collect();
    let pending: Vec<String> = checks
        .iter()
        .filter(|c| {
            c.get("result")
                .and_then(Value::as_str)
                .is_some_and(|r| r.eq_ignore_ascii_case("PENDING"))
        })
        .filter_map(|c| c.get("name").and_then(Value::as_str).map(String::from))
        .collect();
    if !fail.is_empty() {
        ("fail".into(), format!("failing: {}", fail.join(", ")))
    } else if !pending.is_empty() {
        (
            "warn".into(),
            format!("still pending on BRAIN: {}", pending.join(", ")),
        )
    } else {
        ("pass".into(), format!("{} checks passed", checks.len()))
    }
}

fn corr_state(v: &Value, what: &str) -> (String, String) {
    match v.get("max").and_then(Value::as_f64) {
        Some(m) if m >= MAX_SELF_CORRELATION => (
            "fail".into(),
            format!("highest {what} {m:.2} (limit {MAX_SELF_CORRELATION})"),
        ),
        Some(m) => ("pass".into(), format!("highest {what} {m:.2}")),
        None => ("warn".into(), format!("BRAIN returned no maximum {what}")),
    }
}

/// The items a person may waive with a reason.
pub const WAIVABLE: [&str; 10] = [
    "hypothesis",
    "holdout",
    "deflated",
    "plateau",
    "ablation",
    "selfCorrelation",
    "prodCorrelation",
    "merged",
    "description",
    "bestVersion",
];

fn item(
    key: &str,
    step: Option<ReviewStep>,
    label: &str,
    state: &str,
    detail: impl Into<String>,
    required: bool,
) -> ChecklistItem {
    ChecklistItem {
        key: key.into(),
        step,
        label: label.into(),
        state: state.into(),
        detail: detail.into(),
        fetched_at: None,
        required,
        waivable: WAIVABLE.contains(&key),
        waiver: None,
    }
}

/// The research side of the checklist: the hypothesis, its held-out period, the deflated Sharpe,
/// and what the robustness instruments found.
fn research_items(store: &Store, catalog: &dyn Catalog, alpha_id: &str) -> Result<Vec<ChecklistItem>> {
    let mut out = Vec::new();
    let trial = store.trial_for_alpha(alpha_id)?;
    let hypothesis = match &trial {
        Some(t) => store
            .hypothesis_of_trial(&t.id)?
            .map(|h| store.hypothesis(&h))
            .transpose()?,
        None => None,
    };
    out.push(match (&trial, &hypothesis) {
        (None, _) => item(
            "hypothesis",
            None,
            "A hypothesis is attached",
            "fail",
            "not simulated through Pitwall, so no hypothesis records why it should work",
            true,
        ),
        (Some(_), None) => item(
            "hypothesis",
            None,
            "A hypothesis is attached",
            "fail",
            "simulated without a hypothesis; file its trial under one on the Research screen",
            true,
        ),
        (Some(_), Some(h)) if h.sealed_at.is_none() => item(
            "hypothesis",
            None,
            "A hypothesis is attached",
            "fail",
            format!(
                "“{}” was never sealed: the plan could still change after the results",
                h.draft.title
            ),
            true,
        ),
        (Some(_), Some(h)) if h.draft.idea.trim().is_empty() && h.draft.mechanism.trim().is_empty() => item(
            "hypothesis",
            None,
            "A hypothesis is attached",
            "fail",
            format!("“{}” does not say what the idea is", h.draft.title),
            true,
        ),
        (Some(_), Some(h)) => item(
            "hypothesis",
            None,
            "A hypothesis is attached",
            "pass",
            format!("“{}”, sealed", h.draft.title),
            true,
        ),
    });
    out.push(match &hypothesis {
        Some(h) if h.draft.test_period.is_some() && h.unsealed_at.is_some() => item(
            "holdout",
            None,
            "The held-out period was looked at",
            "pass",
            format!(
                "{} looked at, on the record",
                h.draft
                    .test_period
                    .clone()
                    .unwrap_or_default()
                    .replace("..", " to ")
            ),
            true,
        ),
        Some(h) if h.draft.test_period.is_some() => item(
            "holdout",
            None,
            "The held-out period was looked at",
            "fail",
            "look at the held-out period (Research) and see that it agrees with the rest before submitting",
            true,
        ),
        _ => item(
            "holdout",
            None,
            "The held-out period was looked at",
            "skip",
            "no held-out period was set",
            false,
        ),
    });

    let deflated = match &hypothesis {
        Some(h) => store
            .hypothesis_view(&h.id)?
            .integrity
            .map(|g| (g.deflated, g.attempts as usize, "this hypothesis's search")),
        None => None,
    }
    .or(store
        .family_integrity(alpha_id, pw_store::integrity::ASSUMED_IS_DAYS)?
        .map(|g| (g.deflated, g.family_size, "its expression family")));
    out.push(match deflated {
        Some((d, n, of)) if d >= MIN_DEFLATED => item(
            "deflated",
            None,
            "Deflated Sharpe",
            "pass",
            format!("{:.0}% against {of} ({n} tries)", d * 100.0),
            true,
        ),
        Some((d, n, of)) => item(
            "deflated",
            None,
            "Deflated Sharpe",
            "fail",
            format!(
                "{:.0}% against {of} ({n} tries); {:.0}% is asked",
                d * 100.0,
                MIN_DEFLATED * 100.0
            ),
            true,
        ),
        None => item(
            "deflated",
            None,
            "Deflated Sharpe",
            "pending",
            "no in-sample Sharpe in the warehouse yet; fetch the alpha",
            true,
        ),
    });

    match crate::robust::robustness(store, catalog, alpha_id) {
        Ok(r) => {
            for (key, label, inst) in [
                (
                    "plateau",
                    "No knife-edge parameters",
                    crate::robust::Instrument::Plateau,
                ),
                ("ablation", "No dead parts", crate::robust::Instrument::Ablation),
            ] {
                let v = r.instrument(inst).map(|i| i.verdict.clone());
                let (state, detail) = match v {
                    Some(v) if v.state == "pending" => (
                        "pending".to_string(),
                        format!("{}; run it from the robustness panel", v.detail),
                    ),
                    // A dead part is a choice to keep complexity: it needs saying.
                    Some(v) if key == "ablation" && v.state == "warn" => ("fail".to_string(), v.detail),
                    Some(v) => (v.state, v.detail),
                    None => ("skip".to_string(), "nothing to vary".to_string()),
                };
                out.push(item(key, None, label, &state, detail, true));
            }
        }
        Err(e) => {
            out.push(item(
                "plateau",
                None,
                "No knife-edge parameters",
                "skip",
                e.to_string(),
                false,
            ));
            out.push(item(
                "ablation",
                None,
                "No dead parts",
                "skip",
                e.to_string(),
                false,
            ));
        }
    }
    Ok(out)
}

/// Required and never waived: at its worst the alpha may not lose more than it makes in a year.
fn drawdown_item(store: &Store, alpha_id: &str) -> ChecklistItem {
    let is = store.alpha(alpha_id).ok().and_then(|a| a.in_sample);
    let label = "The drawdown is below the returns";
    match is
        .as_ref()
        .map(|s| (crate::judge::drawdown_below_returns(s), s.drawdown, s.returns))
    {
        Some((Some(true), Some(dd), Some(ret))) => item(
            "drawdown",
            None,
            label,
            "pass",
            format!(
                "drawdown {:.2}% under returns {:.2}%",
                dd.abs() * 100.0,
                ret * 100.0
            ),
            true,
        ),
        Some((Some(false), Some(dd), Some(ret))) => item(
            "drawdown",
            None,
            label,
            "fail",
            format!(
                "drawdown {:.2}% is not below returns {:.2}%: smooth it, neutralize by a finer group, clip its extremes or lower the truncation",
                dd.abs() * 100.0,
                ret * 100.0
            ),
            true,
        ),
        _ => item(
            "drawdown",
            None,
            label,
            "pending",
            "BRAIN has not reported its drawdown and returns yet",
            true,
        ),
    }
}

fn description_item(store: &Store, alpha_id: &str) -> ChecklistItem {
    let label = "A description is written";
    let Ok(a) = store.alpha(alpha_id) else {
        return item(
            "description",
            None,
            label,
            "pending",
            "the alpha is not in the warehouse yet",
            true,
        );
    };
    let parts: Vec<(&str, usize)> = if a.kind == Some(pw_brain::SimulationKind::Super) {
        vec![
            (
                "selection",
                a.selection
                    .as_ref()
                    .and_then(|c| c.description.as_deref())
                    .map_or(0, |d| d.trim().chars().count()),
            ),
            (
                "combo",
                a.combo
                    .as_ref()
                    .and_then(|c| c.description.as_deref())
                    .map_or(0, |d| d.trim().chars().count()),
            ),
        ]
    } else {
        vec![(
            "alpha",
            a.regular
                .as_ref()
                .and_then(|c| c.description.as_deref())
                .map_or(0, |d| d.trim().chars().count()),
        )]
    };
    let empty: Vec<&str> = parts.iter().filter(|(_, n)| *n == 0).map(|(p, _)| *p).collect();
    let short: Vec<&str> = parts
        .iter()
        .filter(|(_, n)| *n > 0 && *n < MIN_DESCRIPTION)
        .map(|(p, _)| *p)
        .collect();
    if !empty.is_empty() {
        item(
            "description",
            None,
            label,
            "fail",
            format!(
                "no {} description; write the idea, the data and the operators on BRAIN, then fetch the alpha again",
                empty.join(" or ")
            ),
            true,
        )
    } else if !short.is_empty() {
        item(
            "description",
            None,
            label,
            "warn",
            format!(
                "the {} description is under {MIN_DESCRIPTION} characters (Power Pool asks for at least that)",
                short.join(" and ")
            ),
            true,
        )
    } else {
        item("description", None, label, "pass", "written", true)
    }
}

fn best_version_item(store: &Store, alpha_id: &str) -> Result<ChecklistItem> {
    let label = "This is the best version";
    Ok(
        match store.family_integrity(alpha_id, pw_store::integrity::ASSUMED_IS_DAYS)? {
            Some(g) if g.family_size <= 1 => item(
                "bestVersion",
                None,
                label,
                "skip",
                "no sibling in its family yet",
                false,
            ),
            Some(g) if g.rank == 1 => item(
                "bestVersion",
                None,
                label,
                "pass",
                format!("the best of {} in its family", g.family_size),
                false,
            ),
            Some(g) => item(
                "bestVersion",
                None,
                label,
                "warn",
                format!(
                    "{} of {} siblings do better (best Sharpe {:.2} against {:.2}); compare before submitting",
                    g.rank - 1,
                    g.family_size,
                    g.family_best,
                    g.sharpe
                ),
                false,
            ),
            None => item(
                "bestVersion",
                None,
                label,
                "skip",
                "no in-sample Sharpe to compare",
                false,
            ),
        },
    )
}

/// The review as recorded so far, with the whole pre-submission checklist. `consultant` makes
/// production correlation required (BRAIN offers it to consultants only).
pub fn review(store: &Store, catalog: &dyn Catalog, alpha_id: &str, consultant: bool) -> Result<Review> {
    let record = store.review_record(alpha_id)?;
    let status = store.alpha(alpha_id).ok().and_then(|a| a.status);
    let fetched = |key: &str,
                   step,
                   label: &str,
                   value: &Option<Value>,
                   at,
                   required,
                   judge: &dyn Fn(&Value) -> (String, String)| {
        let (state, detail) = match value {
            Some(v) => judge(v),
            None if required => ("pending".into(), "not fetched yet".into()),
            None => ("skip".into(), "optional".into()),
        };
        ChecklistItem {
            fetched_at: at,
            ..item(key, Some(step), label, &state, detail, required)
        }
    };
    let mut checklist = research_items(store, catalog, alpha_id)?;
    checklist.push(drawdown_item(store, alpha_id));
    checklist.insert(
        2,
        fetched(
            "checks",
            ReviewStep::Checks,
            "BRAIN's submission checks",
            &record.checks,
            record.checks_at,
            true,
            &checks_state,
        ),
    );
    checklist.push(fetched(
        "selfCorrelation",
        ReviewStep::SelfCorrelation,
        "Self-correlation",
        &record.self_correlation,
        record.self_at,
        true,
        &|v| corr_state(v, "self-correlation"),
    ));
    checklist.push(fetched(
        "prodCorrelation",
        ReviewStep::ProdCorrelation,
        "Production correlation",
        &record.prod_correlation,
        record.prod_at,
        consultant,
        &|v| corr_state(v, "production correlation"),
    ));
    checklist.push(fetched(
        "merged",
        ReviewStep::Merged,
        "Merged performance reviewed",
        &record.merged,
        record.merged_at,
        true,
        &|_| ("pass".into(), "fetched; compare before and after".into()),
    ));
    checklist.push(description_item(store, alpha_id));
    checklist.push(best_version_item(store, alpha_id)?);

    let waivers = store.waivers(alpha_id)?;
    for c in &mut checklist {
        if c.waivable {
            c.waiver = waivers.iter().rev().find(|w| w.item == c.key).cloned();
        }
    }
    let blockers: Vec<String> = checklist
        .iter()
        .filter(|c| c.required && (c.state == "fail" || c.state == "pending") && c.waiver.is_none())
        .map(|c| format!("{}: {}", c.label, c.detail))
        .collect();
    let submitted = record.submitted_at.is_some() || status.as_deref() == Some("ACTIVE");
    Ok(Review {
        alpha_id: alpha_id.into(),
        ready: blockers.is_empty() && !submitted,
        blockers,
        checklist,
        record,
        status,
    })
}

/// Accepts a checklist item as it is, with a written reason that stays on record.
pub fn waive(store: &Store, alpha_id: &str, item: &str, reason: &str) -> Result<Waiver> {
    if !WAIVABLE.contains(&item) {
        return Err(RaceError::Invalid(if item == "checks" {
            "BRAIN's own checks cannot be waived; BRAIN decides them".into()
        } else if item == "drawdown" {
            "a drawdown at or above the returns cannot be waived: repair the alpha instead".into()
        } else {
            format!("there is no checklist item called {item}")
        }));
    }
    Ok(store.add_waiver(alpha_id, item, reason)?)
}

/// Fetches one step from BRAIN (waiting while BRAIN computes it, up to a limit) and records it.
pub async fn fetch_step(
    session: &SessionManager,
    store: &Store,
    alpha_id: &str,
    step: ReviewStep,
) -> Result<bool> {
    let wait = if step == ReviewStep::Checks { CHECK_WAIT } else { STEP_WAIT };
    fetch_step_with_wait(session, store, alpha_id, step, wait).await
}

/// A short wait lets interactive callers display any checks BRAIN has already returned.
pub async fn fetch_step_with_wait(
    session: &SessionManager,
    store: &Store,
    alpha_id: &str,
    step: ReviewStep,
    wait: Duration,
) -> Result<bool> {
    let started = Instant::now();
    loop {
        let id = alpha_id.to_string();
        let got: Fetch<Value> = match step {
            ReviewStep::Checks => match session
                .run(|c| {
                    let id = id.clone();
                    async move { c.check(&id).await }
                })
                .await?
            {
                // A check still PENDING (correlations being computed) is asked again, not taken as
                // the answer.
                Fetch::Ready(checks)
                    if checks.iter().any(|c| {
                        c.result
                            .as_deref()
                            .is_some_and(|r| r.eq_ignore_ascii_case("PENDING"))
                    }) =>
                {
                    store.put_checks(alpha_id, &checks)?;
                    Fetch::Wait(Duration::from_secs(5))
                }
                Fetch::Ready(checks) => {
                    store.put_checks(alpha_id, &checks)?;
                    Fetch::Ready(serde_json::to_value(&checks).unwrap_or(Value::Null))
                }
                Fetch::Wait(d) => Fetch::Wait(d),
            },
            ReviewStep::SelfCorrelation | ReviewStep::ProdCorrelation => {
                let prod = step == ReviewStep::ProdCorrelation;
                let r = session
                    .run(|c| {
                        let id = id.clone();
                        async move {
                            if prod {
                                c.prod_correlation(&id).await
                            } else {
                                c.self_correlation(&id).await
                            }
                        }
                    })
                    .await?;
                match r {
                    Fetch::Ready(corr) => Fetch::Ready(json!({
                        "max": corr.max, "min": corr.min,
                        "table": serde_json::to_value(&corr.table).unwrap_or(Value::Null),
                    })),
                    Fetch::Wait(d) => Fetch::Wait(d),
                }
            }
            ReviewStep::Merged => {
                session
                    .run(|c| {
                        let id = id.clone();
                        async move { c.before_after_performance(&id).await }
                    })
                    .await?
            }
        };
        match got {
            Fetch::Ready(v) => {
                store.save_review_step(alpha_id, step, &v)?;
                return Ok(true);
            }
            Fetch::Wait(d) if started.elapsed() + d <= wait =>
            {
                tokio::time::sleep(d.max(Duration::from_millis(200))).await
            }
            Fetch::Wait(_) => return Ok(false),
        }
    }
}

/// How a submission ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "outcome", content = "message")]
pub enum SubmitOutcome {
    Submitted,
    /// BRAIN is still processing; check again later.
    Pending,
    Refused(String),
}

/// Submits after a person's click. Refuses unless the review is complete and clean.
pub async fn submit(
    session: &SessionManager,
    store: &Store,
    catalog: &(dyn Catalog + Sync),
    alpha_id: &str,
    consultant: bool,
) -> Result<SubmitOutcome> {
    let r = review(store, catalog, alpha_id, consultant)?;
    if !r.ready {
        return Err(RaceError::Invalid(if r.blockers.is_empty() {
            "this alpha is already submitted".into()
        } else {
            format!("finish the review first: {}", r.blockers.join("; "))
        }));
    }
    let id = alpha_id.to_string();
    let first = session
        .run(|c| {
            let id = id.clone();
            async move { c.submit(&id).await }
        })
        .await;
    let mut outcome = match first {
        Ok(Fetch::Ready(true)) => SubmitOutcome::Submitted,
        Ok(Fetch::Ready(false)) => SubmitOutcome::Refused("BRAIN did not accept the submission".into()),
        Ok(Fetch::Wait(_)) => SubmitOutcome::Pending,
        Err(SessionError::Brain(BrainError::Http { status, body })) => SubmitOutcome::Refused(format!(
            "BRAIN answered {status}: {}",
            body.chars().take(300).collect::<String>()
        )),
        Err(SessionError::Brain(BrainError::Validation(v))) => SubmitOutcome::Refused(v.to_string()),
        Err(e) => return Err(e.into()),
    };
    // Poll a little while BRAIN processes it.
    let started = Instant::now();
    while outcome == SubmitOutcome::Pending && started.elapsed() < STEP_WAIT {
        tokio::time::sleep(Duration::from_secs(2)).await;
        outcome = match session
            .run(|c| {
                let id = id.clone();
                async move { c.submission_status(&id).await }
            })
            .await?
        {
            Fetch::Ready(true) => SubmitOutcome::Submitted,
            Fetch::Ready(false) => SubmitOutcome::Refused("BRAIN did not accept the submission".into()),
            Fetch::Wait(_) => SubmitOutcome::Pending,
        };
    }
    let label = match &outcome {
        SubmitOutcome::Submitted => "submitted".to_string(),
        SubmitOutcome::Pending => "pending".to_string(),
        SubmitOutcome::Refused(m) => format!("refused: {m}"),
    };
    store.mark_submitted(alpha_id, &label)?;
    if outcome == SubmitOutcome::Submitted {
        // Refresh the mirror so the alpha's status reads ACTIVE.
        if let Ok(Fetch::Ready(a)) = session
            .run(|c| {
                let id = id.clone();
                async move { c.get_alpha(&id).await }
            })
            .await
        {
            let hashes = pw_sync::code_hashes(&a);
            store.upsert_alpha(&a, hashes.as_ref())?;
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn settings_come_from_the_accounts_options() {
        let store = Store::open_in_memory().unwrap();
        assert!(
            settings_for(&store, None, None, None, None, &Default::default()).is_err(),
            "access unknown"
        );
        let schema = pw_brain::SettingsSchema::from_options(&json!({"actions": {"POST": {"settings": {"children": {
            "instrumentType": {"type": "choice", "choices": [{"value": "EQUITY"}]},
            "region": {"type": "choice", "choices": {"instrumentType": {"EQUITY": [{"value": "EUR"}, {"value": "ASI"}]}}},
            "delay": {"type": "choice", "choices": {"instrumentType": {"EQUITY": {"region": {"EUR": [{"value": 1}], "ASI": [{"value": 1}]}}}}},
            "universe": {"type": "choice", "choices": {"instrumentType": {"EQUITY": {"region": {"EUR": [{"value": "TOP2500"}], "ASI": [{"value": "MINVOL1M"}]}}}}},
            "neutralization": {"type": "choice", "choices": {"instrumentType": {"EQUITY": {"region": {
                "EUR": [{"value": "NONE"}, {"value": "MARKET"}, {"value": "SECTOR"}, {"value": "COUNTRY"}],
                "ASI": [{"value": "MARKET"}]}}}}},
            "pasteurization": {"type": "choice", "choices": [{"value": "ON"}, {"value": "OFF"}]},
            "decay": {"type": "integer", "minValue": 0, "maxValue": 512}
        }}}}}))
        .unwrap();
        store.save_settings_schema(&schema).unwrap();
        let s = settings_for(&store, None, None, None, None, &Default::default()).unwrap();
        assert_eq!(
            (s.region.as_str(), s.universe.as_str(), s.neutralization.as_str()),
            ("EUR", "TOP2500", "SECTOR")
        );
        let asi = settings_for(&store, None, Some("asi"), None, None, &Default::default()).unwrap();
        assert_eq!(
            (asi.universe.as_str(), asi.neutralization.as_str()),
            ("MINVOL1M", "MARKET")
        );
        assert!(settings_for(&store, None, Some("USA"), None, None, &Default::default()).is_err());
        assert!(settings_for(&store, None, Some("EUR"), Some(0), None, &Default::default()).is_err());
        let mut o = serde_json::Map::new();
        o.insert("decay".into(), json!(900));
        let bad = settings_for(&store, None, None, None, None, &o).unwrap();
        assert!(
            settings_problems(&store, &bad)
                .unwrap()
                .iter()
                .any(|p| p.contains("at most 512"))
        );
    }

    #[test]
    fn duplicates_serialize_for_the_window() {
        let d = Duplicate::Trial {
            trial_id: "T1".into(),
            state: "done".into(),
            alpha_id: Some("A1".into()),
        };
        assert_eq!(
            serde_json::to_value(&d).unwrap(),
            json!({"kind": "trial", "trialId": "T1", "state": "done", "alphaId": "A1"})
        );
        assert_eq!(
            serde_json::to_value(SubmitOutcome::Refused("no".into())).unwrap(),
            json!({"outcome": "refused", "message": "no"})
        );
    }
}
