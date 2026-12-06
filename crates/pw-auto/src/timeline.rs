//! Why a campaign candidate failed, and what was tried since.
//!
//! A rejected candidate's story in one place: the gates it passed and the one that stopped it (its
//! gate trail), the repairs the campaign tried on it (its children, each with how it did), and the
//! next repair worth trying — chosen from the judge's repairs for what failed, skipping the ones
//! already tried and the rework methods you turned off — ready to simulate with one click.

use pw_store::Store;
use pw_store::campaigns::{Candidate, GateRecord};
use serde::Serialize;

use crate::judge;

/// One repair the campaign tried on the candidate.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tried {
    pub candidate_id: String,
    pub expression: String,
    pub stage: String,
    pub reject_gate: Option<String>,
    pub why: String,
}

/// The next repair worth simulating.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NextRepair {
    /// `smooth`, `reverse`…
    pub action: String,
    pub expression: String,
    pub settings: pw_brain::Settings,
    pub why: String,
}

/// A candidate's story.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    pub candidate_id: String,
    pub expression: String,
    pub stage: String,
    pub reject_gate: Option<String>,
    /// What failed, in words (`turnover too high`…), from the result's own checks.
    pub failure: Option<String>,
    pub gates: Vec<GateRecord>,
    pub tried: Vec<Tried>,
    pub next: Option<NextRepair>,
    /// Why there is no next repair, when there is none.
    pub no_next: Option<String>,
}

fn failure_words(kind: judge::FailKind) -> &'static str {
    match kind {
        judge::FailKind::Sign => "the sign is wrong: it would pass, or nearly, reversed",
        judge::FailKind::Turnover => "it trades too much (turnover high, or fitness low from trading)",
        judge::FailKind::Concentrated => "too much weight on a few stocks",
        judge::FailKind::Drawdown => "its drawdown is larger than its returns",
        judge::FailKind::Slow => "it trades too little (turnover too low)",
        judge::FailKind::Weak => "Sharpe or fitness below the bar",
    }
}

/// The story of `candidate_id` in its campaign.
pub fn timeline(store: &Store, candidate_id: &str) -> pw_store::Result<Timeline> {
    let cand = store.candidate(candidate_id)?;
    let gates = store.gate_trail(candidate_id)?;
    let siblings = store.candidates(&cand.campaign_id, &[], None)?;
    let children: Vec<&Candidate> = siblings
        .iter()
        .filter(|c| c.parent_id.as_deref() == Some(candidate_id))
        .collect();
    let tried: Vec<Tried> = children
        .iter()
        .map(|c| Tried {
            candidate_id: c.id.clone(),
            expression: c.expression.clone(),
            stage: c.stage.as_str().to_string(),
            reject_gate: c.reject_gate.clone(),
            why: c.rationale.clone(),
        })
        .collect();
    let stats = cand
        .alpha_id
        .as_deref()
        .and_then(|id| store.alpha(id).ok())
        .and_then(|a| a.in_sample);
    let kind = stats.as_ref().and_then(judge::fail_kind);
    let mut out = Timeline {
        candidate_id: cand.id.clone(),
        expression: cand.expression.clone(),
        stage: cand.stage.as_str().to_string(),
        reject_gate: cand.reject_gate.clone(),
        failure: kind.map(|k| failure_words(k).to_string()),
        gates,
        tried,
        next: None,
        no_next: None,
    };
    let Some(kind) = kind else {
        out.no_next = Some(if stats.is_none() {
            "no simulated result to read what failed from".into()
        } else {
            "BRAIN's checks report no failure to repair: it stopped at a later gate".into()
        });
        return Ok(out);
    };
    let Ok(settings) = serde_json::from_value::<pw_brain::Settings>(cand.settings.clone()) else {
        out.no_next = Some("its settings could not be read".into());
        return Ok(out);
    };
    let off = crate::methods::disabled(store);
    let used: Vec<&str> = children.iter().map(|c| c.arm.as_str()).collect();
    let offered = store.neutralizations_for(&settings.instrument_type, &settings.region, settings.delay)?;
    let catalog = crate::catalog::compiler_catalog(store)?.unwrap_or_default();
    let has = |name: &str| {
        !crate::opref::blacklisted(name)
            && (catalog.operators.is_empty()
                || (catalog.operators.contains_key(name) && !catalog.withheld.contains_key(name)))
    };
    for action in kind.repairs() {
        if off.contains(action.method()) || used.contains(&judge::repair_arm(kind, *action).as_str()) {
            continue;
        }
        let Some(r) = judge::repair_with(
            &cand.expression,
            kind,
            *action,
            &settings.neutralization,
            settings.truncation,
            &offered,
            &has,
        ) else {
            continue;
        };
        let mut s = settings.clone();
        if let Some(n) = &r.neutralization {
            s.neutralization = n.clone();
        }
        if let Some(t) = r.truncation {
            s.truncation = t;
        }
        out.next = Some(NextRepair {
            action: action.as_str().to_string(),
            expression: r.expression,
            settings: s,
            why: r.reason,
        });
        return Ok(out);
    }
    out.no_next = Some(if children.is_empty() {
        "no repair for what failed suits this expression".into()
    } else {
        "every repair for what failed has been tried".into()
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_failure_kind_has_words() {
        for k in [
            judge::FailKind::Sign,
            judge::FailKind::Turnover,
            judge::FailKind::Concentrated,
            judge::FailKind::Drawdown,
            judge::FailKind::Slow,
            judge::FailKind::Weak,
        ] {
            assert!(!failure_words(k).is_empty());
            assert!(!k.repairs().is_empty(), "{k:?} has repairs to try");
        }
    }
}
