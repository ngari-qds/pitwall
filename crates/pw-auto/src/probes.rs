//! The probe kit (roadmap 6.3, docs/SETTINGS-ADVISOR.md L2): what a data field is like, measured
//! with a few simulations of 0/1 signals and read from their long counts.
//!
//! A **quick dossier** costs two simulations: `ts_std_dev(x, N) != 0 ? 1 : 0` at N = 22 and 66,
//! compared with the coverage BRAIN already reports. The **full dossier** adds N = 5 and `x != 0`.
//! Probes run with neutralization NONE and decay 0, as `probe` trials, so they never count toward a
//! deflated Sharpe. Results are found again by request, so a probe is never paid for twice; for a
//! large dataset one field per family of near-identical fields is probed by default.

use pw_brain::{Settings, SimulationKind};
use pw_fx::Catalog;
use pw_store::Store;
use pw_store::catalog::ScopeKey;
use pw_store::intel::{FieldFamily, family_stem, field_families};
use pw_store::ledger::TrialKind;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::race::{
    Duplicate, ManualRequest, Queued, RaceError, Result, TrialLink, find_duplicate, queue_linked,
    request_identity, settings_for,
};
use crate::robust::universe_size;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Probe {
    Freq5,
    Freq22,
    Freq66,
    NonZero,
}

pub const QUICK: [Probe; 2] = [Probe::Freq22, Probe::Freq66];
pub const FULL: [Probe; 4] = [Probe::Freq5, Probe::Freq22, Probe::Freq66, Probe::NonZero];

impl Probe {
    pub fn name(self) -> &'static str {
        match self {
            Probe::Freq5 => "changed within 5 days",
            Probe::Freq22 => "changed within 22 days",
            Probe::Freq66 => "changed within 66 days",
            Probe::NonZero => "not zero",
        }
    }

    pub fn expression(self, x: &str) -> String {
        match self {
            Probe::Freq5 => format!("ts_std_dev({x}, 5) != 0 ? 1 : 0"),
            Probe::Freq22 => format!("ts_std_dev({x}, 22) != 0 ? 1 : 0"),
            Probe::Freq66 => format!("ts_std_dev({x}, 66) != 0 ? 1 : 0"),
            Probe::NonZero => format!("{x} != 0 ? 1 : 0"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeResult {
    pub probe: Probe,
    pub name: &'static str,
    pub expression: String,
    pub request_hash: String,
    /// `queued`, `running`, `done`, `failed`, or `None` when not run.
    pub state: Option<String>,
    pub alpha_id: Option<String>,
    /// Instruments where the signal is 1, on average (BRAIN's long count).
    pub long_count: Option<f64>,
    /// That count against the instruments the field covers.
    pub share: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dossier {
    pub field: String,
    pub dataset: Option<String>,
    pub kind: String,
    pub description: Option<String>,
    pub scope: String,
    /// From BRAIN's catalog, free.
    pub coverage: Option<f64>,
    pub date_coverage: Option<f64>,
    pub user_count: Option<i64>,
    pub alpha_count: Option<i64>,
    pub family: Option<FieldFamily>,
    /// The family member whose probes are shown, when this field has none of its own.
    pub borrowed_from: Option<String>,
    pub probes: Vec<ProbeResult>,
    /// Simulations still needed for the quick and the full dossier.
    pub quick_cost: u32,
    pub full_cost: u32,
    /// `daily`, `weekly`, `daily or weekly`, `monthly`, `quarterly` or `rare`, once measured.
    pub frequency: Option<String>,
    pub backfill: Option<String>,
    pub windows: Option<String>,
    pub notes: Vec<String>,
}

/// How a field reads in a probe: vector fields are reduced first with the account's own reducer
/// (`vec_avg` where it lists it); group fields are not probed.
fn probe_input(catalog: &dyn Catalog, field: &str, kind: &str) -> Option<String> {
    match kind.to_ascii_uppercase().as_str() {
        "GROUP" => None,
        "VECTOR" => pw_fx::catalog::vector_reducer(catalog, crate::generator::DEFAULT_VECTOR_REDUCER)
            .map(|r| format!("{r}({field})")),
        _ => Some(field.to_string()),
    }
}

/// Probe settings for a scope: the account's own, with neutralization NONE where it is offered
/// and decay 0.
pub fn probe_settings(store: &Store, scope: &ScopeKey) -> Result<Settings> {
    let mut o = Map::new();
    if let Some(schema) = store.settings_schema()?
        && schema
            .neutralizations(&scope.instrument_type, &scope.region, scope.delay)
            .iter()
            .any(|n| n == "NONE")
    {
        o.insert("neutralization".into(), json!("NONE"));
    }
    o.insert("decay".into(), json!(0));
    settings_for(
        store,
        Some(&scope.instrument_type),
        Some(&scope.region),
        Some(scope.delay),
        Some(&scope.universe),
        &o,
    )
}

fn regular(expression: String, settings: &Settings) -> ManualRequest {
    ManualRequest {
        expression,
        settings: settings.clone(),
        label: None,
        hypothesis_id: None,
        kind: SimulationKind::Regular,
        selection: None,
        combo: None,
    }
}

/// What the catalog knows about a field in a scope: kind, dataset, description and metrics.
struct FieldMeta {
    kind: String,
    dataset: Option<String>,
    description: Option<String>,
    coverage: Option<f64>,
    date_coverage: Option<f64>,
    user_count: Option<i64>,
    alpha_count: Option<i64>,
}

fn field_meta(store: &Store, field: &str, scope: &ScopeKey) -> Result<FieldMeta> {
    let f = store.field_in_scope(field, scope)?.ok_or_else(|| {
        RaceError::Invalid(format!(
            "{field} is not listed in {}; fetch that scope's fields first (Data screen)",
            scope.label()
        ))
    })?;
    Ok(FieldMeta {
        kind: f.kind,
        dataset: f.dataset_id,
        description: f.description,
        coverage: f.coverage,
        date_coverage: f.date_coverage,
        user_count: f.user_count,
        alpha_count: f.alpha_count,
    })
}

fn results(
    store: &Store,
    catalog: &dyn Catalog,
    x: &str,
    settings: &Settings,
    covered: Option<f64>,
) -> Result<Vec<ProbeResult>> {
    let mut out = Vec::new();
    for p in FULL {
        let req = regular(p.expression(x), settings);
        let Some((canonical, request_hash)) = request_identity(&req, catalog) else {
            continue;
        };
        let (state, alpha) = match find_duplicate(store, &canonical, &request_hash, settings)? {
            Some(Duplicate::Trial { state, alpha_id, .. }) => (Some(state), alpha_id),
            Some(Duplicate::Mirrored { alpha_id }) => (Some("done".to_string()), Some(alpha_id)),
            None => (None, None),
        };
        let long_count = match &alpha {
            Some(a) => store.alpha_metric(a, "is")?.and_then(|m| m.long_count),
            None => None,
        };
        out.push(ProbeResult {
            probe: p,
            name: p.name(),
            expression: req.expression,
            request_hash,
            state,
            alpha_id: alpha,
            share: long_count.zip(covered).map(|(l, c)| (l / c).min(1.0)),
            long_count,
        });
    }
    Ok(out)
}

fn share(probes: &[ProbeResult], p: Probe) -> Option<f64> {
    probes.iter().find(|r| r.probe == p).and_then(|r| r.share)
}

/// The update-frequency class from the probes, with the backfill and window advice that follows
/// (docs/SETTINGS-ADVISOR.md).
fn classify(probes: &[ProbeResult]) -> Option<(&'static str, &'static str, &'static str)> {
    let (s22, s66) = (share(probes, Probe::Freq22)?, share(probes, Probe::Freq66)?);
    Some(if s22 >= 0.8 {
        match share(probes, Probe::Freq5) {
            Some(s5) if s5 >= 0.8 => ("daily", "none, or up to 5 days", "5–21"),
            Some(_) => ("weekly", "10–20 days", "21–63"),
            None => ("daily or weekly", "up to 20 days", "5–63"),
        }
    } else if s66 >= 0.8 {
        ("monthly", "22–66 days", "63–126")
    } else if s66 >= 0.25 {
        ("quarterly", "66–126 days", "252")
    } else {
        ("rare", "126 days or more", "252 or more")
    })
}

/// A field's dossier in one scope: metadata, the probes and what they say, and what the rest costs.
pub fn dossier(store: &Store, catalog: &dyn Catalog, field: &str, scope: &ScopeKey) -> Result<Dossier> {
    let meta = field_meta(store, field, scope)?;
    let mut notes = Vec::new();
    let family = match &meta.dataset {
        Some(d) => {
            let ids: Vec<String> = store
                .fields_in_scope(scope)?
                .into_iter()
                .filter(|(_, _, ds)| ds.as_deref() == Some(d.as_str()))
                .map(|(id, _, _)| id)
                .collect();
            let stem = family_stem(field);
            field_families(&ids).into_iter().find(|f| f.stem == stem)
        }
        None => None,
    };
    let Some(x) = probe_input(catalog, field, &meta.kind) else {
        notes.push("Group fields are not probed: their values are labels, not measurements.".into());
        return Ok(Dossier {
            field: field.into(),
            dataset: meta.dataset,
            kind: meta.kind,
            description: meta.description,
            scope: scope.label(),
            coverage: meta.coverage,
            date_coverage: meta.date_coverage,
            user_count: meta.user_count,
            alpha_count: meta.alpha_count,
            family,
            borrowed_from: None,
            probes: Vec::new(),
            quick_cost: 0,
            full_cost: 0,
            frequency: None,
            backfill: None,
            windows: None,
            notes,
        });
    };
    let settings = probe_settings(store, scope)?;
    let covered = match (meta.coverage, universe_size(&scope.universe)) {
        (Some(c), Some(n)) if c > 0.0 => Some(c * n),
        _ => None,
    };
    let mut probes = results(store, catalog, &x, &settings, covered)?;
    // Without its own results, a family member's stand in (same dataset, same scope).
    let mut borrowed_from = None;
    if probes.iter().all(|p| p.state.is_none())
        && let Some(f) = &family
    {
        for m in f.members.iter().filter(|m| m.as_str() != field) {
            let Ok(mm) = field_meta(store, m, scope) else {
                continue;
            };
            let Some(mx) = probe_input(catalog, m, &mm.kind) else {
                continue;
            };
            let mc = match (mm.coverage, universe_size(&scope.universe)) {
                (Some(c), Some(n)) if c > 0.0 => Some(c * n),
                _ => None,
            };
            let theirs = results(store, catalog, &mx, &settings, mc)?;
            if theirs.iter().any(|p| p.state.as_deref() == Some("done")) {
                notes.push(format!(
                    "Measured on {m}, from the same family; probe this field to measure it directly."
                ));
                probes = theirs;
                borrowed_from = Some(m.clone());
                break;
            }
        }
    }
    // A covered count from `x != 0` is better than coverage × universe size when it exists.
    if let Some(nz) = probes
        .iter()
        .find(|p| p.probe == Probe::NonZero)
        .and_then(|p| p.long_count)
        && nz > 0.0
    {
        for p in probes.iter_mut().filter(|p| p.probe != Probe::NonZero) {
            p.share = p.long_count.map(|l| (l / nz).min(1.0));
        }
        if let Some(c) = covered {
            let nonzero = (nz / c).min(1.0);
            notes.push(format!(
                "{:.0}% of the covered instruments are not zero.",
                nonzero * 100.0
            ));
        }
    } else if covered.is_none() {
        notes.push(format!(
            "{} is not a TOP-N universe and BRAIN reports no coverage count here: the full dossier's `x != 0` probe gives the denominator.",
            scope.universe
        ));
    }
    let missing = |set: &[Probe]| -> u32 {
        if borrowed_from.is_some() {
            return set.len() as u32;
        }
        set.iter()
            .filter(|p| probes.iter().any(|r| r.probe == **p && r.state.is_none()))
            .count() as u32
    };
    let (quick_cost, full_cost) = (missing(&QUICK), missing(&FULL));
    let class = classify(&probes);
    Ok(Dossier {
        field: field.into(),
        dataset: meta.dataset,
        kind: meta.kind,
        description: meta.description,
        scope: scope.label(),
        coverage: meta.coverage,
        date_coverage: meta.date_coverage,
        user_count: meta.user_count,
        alpha_count: meta.alpha_count,
        family,
        borrowed_from,
        probes,
        quick_cost,
        full_cost,
        frequency: class.map(|c| c.0.to_string()),
        backfill: class.map(|c| c.1.to_string()),
        windows: class.map(|c| c.2.to_string()),
        notes,
    })
}

/// Queues a field's quick (or full) dossier: only the probes that have no result yet.
pub fn queue_dossier(
    store: &Store,
    catalog: &dyn Catalog,
    field: &str,
    scope: &ScopeKey,
    full: bool,
) -> Result<Vec<Queued>> {
    let meta = field_meta(store, field, scope)?;
    let Some(x) = probe_input(catalog, field, &meta.kind) else {
        return Err(RaceError::Invalid(format!(
            "{field} is a group field; group fields are not probed"
        )));
    };
    let settings = probe_settings(store, scope)?;
    let want: &[Probe] = if full { &FULL } else { &QUICK };
    let existing = results(store, catalog, &x, &settings, None)?;
    let requests: Vec<(ManualRequest, TrialLink)> = want
        .iter()
        .filter(|p| existing.iter().any(|r| r.probe == **p && r.state.is_none()))
        .map(|p| {
            let mut req = regular(p.expression(&x), &settings);
            req.label = Some(format!("probe · {field} · {}", p.name()));
            (
                req,
                TrialLink {
                    origin: pw_store::ledger::Origin::Human,
                    kind: TrialKind::Probe,
                    parent_trial_id: None,
                    capsule: json!({ "probeOf": field, "probe": p, "scope": scope.label() }),
                },
            )
        })
        .collect();
    if requests.is_empty() {
        return Ok(Vec::new());
    }
    let linked: Vec<(&ManualRequest, TrialLink)> = requests.iter().map(|(r, l)| (r, l.clone())).collect();
    queue_linked(store, catalog, &linked, false)
}

/// The fields of a dataset a quick dossier would probe in a scope (one per family, and every field
/// with no family; group fields left out), and what it costs.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetProbePlan {
    pub dataset: String,
    pub scope: String,
    pub fields: Vec<String>,
    /// Fields left out because a family member stands for them.
    pub represented: u32,
    pub cost: u32,
}

pub fn dataset_probe_plan(
    store: &Store,
    catalog: &dyn Catalog,
    dataset: &str,
    scope: &ScopeKey,
) -> Result<DatasetProbePlan> {
    let rows: Vec<(String, String)> = store
        .fields_in_scope(scope)?
        .into_iter()
        .filter(|(_, _, ds)| ds.as_deref() == Some(dataset))
        .map(|(id, kind, _)| (id, kind))
        .collect();
    let ids: Vec<String> = rows
        .iter()
        .filter(|(_, k)| !k.eq_ignore_ascii_case("GROUP"))
        .map(|(i, _)| i.clone())
        .collect();
    let families = field_families(&ids);
    let mut represented = 0;
    let mut fields: Vec<String> = Vec::new();
    for id in &ids {
        match families.iter().find(|f| f.members.contains(id)) {
            Some(f) if f.members[0] != *id => represented += 1,
            _ => fields.push(id.clone()),
        }
    }
    let settings = probe_settings(store, scope)?;
    let mut cost = 0;
    for f in &fields {
        let kind = rows
            .iter()
            .find(|(i, _)| i == f)
            .map(|(_, k)| k.as_str())
            .unwrap_or("MATRIX");
        if let Some(x) = probe_input(catalog, f, kind) {
            cost += results(store, catalog, &x, &settings, None)?
                .iter()
                .filter(|r| QUICK.contains(&r.probe) && r.state.is_none())
                .count() as u32;
        }
    }
    Ok(DatasetProbePlan {
        dataset: dataset.into(),
        scope: scope.label(),
        fields,
        represented,
        cost,
    })
}

/// Queues the quick dossier of every field in a dataset's probe plan.
pub fn queue_dataset_probes(
    store: &Store,
    catalog: &dyn Catalog,
    dataset: &str,
    scope: &ScopeKey,
) -> Result<usize> {
    let plan = dataset_probe_plan(store, catalog, dataset, scope)?;
    let mut n = 0;
    for f in &plan.fields {
        n += queue_dossier(store, catalog, f, scope, false)?
            .iter()
            .filter(|q| q.trial_id.is_some())
            .count();
    }
    Ok(n)
}

/// A scope from its label (`EQUITY·USA·1·TOP3000`).
pub fn scope_from_label(label: &str) -> Option<ScopeKey> {
    let mut p = label.split('·');
    let (it, region, delay, universe) = (p.next()?, p.next()?, p.next()?.parse().ok()?, p.next()?);
    Some(ScopeKey::new(it, region, delay, universe))
}

/// Serialised for the CLI.
pub fn to_json(d: &Dossier) -> Value {
    serde_json::to_value(d).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(p: Probe, share: Option<f64>) -> ProbeResult {
        ProbeResult {
            probe: p,
            name: p.name(),
            expression: String::new(),
            request_hash: String::new(),
            state: Some("done".into()),
            alpha_id: None,
            long_count: None,
            share,
        }
    }

    #[test]
    fn frequency_classes_follow_the_probes() {
        assert_eq!(
            classify(&[r(Probe::Freq22, Some(0.95)), r(Probe::Freq66, Some(1.0))])
                .unwrap()
                .0,
            "daily or weekly"
        );
        assert_eq!(
            classify(&[
                r(Probe::Freq5, Some(0.9)),
                r(Probe::Freq22, Some(0.95)),
                r(Probe::Freq66, Some(1.0))
            ])
            .unwrap()
            .0,
            "daily"
        );
        assert_eq!(
            classify(&[r(Probe::Freq22, Some(0.4)), r(Probe::Freq66, Some(0.9))])
                .unwrap()
                .0,
            "monthly"
        );
        assert_eq!(
            classify(&[r(Probe::Freq22, Some(0.1)), r(Probe::Freq66, Some(0.3))])
                .unwrap()
                .0,
            "quarterly"
        );
        assert_eq!(
            classify(&[r(Probe::Freq22, Some(0.01)), r(Probe::Freq66, Some(0.05))])
                .unwrap()
                .0,
            "rare"
        );
        assert!(classify(&[r(Probe::Freq22, None)]).is_none());
        assert_eq!(
            Probe::Freq22.expression("vec_avg(x)"),
            "ts_std_dev(vec_avg(x), 22) != 0 ? 1 : 0"
        );
        assert_eq!(
            scope_from_label("EQUITY·USA·1·TOP3000").unwrap().universe,
            "TOP3000"
        );
    }
}
