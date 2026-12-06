//! A campaign's report (L6): what it set out to do, every spec version with its reason, how its
//! budget went, the funnel and where candidates fell out, what the bandit learned, the best
//! candidates with their descriptions, and the journal. Plain Markdown, written from the records
//! only, so it can be shared or archived as it is.

use std::fmt::Write as _;

use pw_store::Store;
use pw_store::campaigns::{Arm, Campaign, Candidate, Funnel, JournalEntry, SpecVersion, Stage};
use serde_json::Value;

use crate::spec::{CampaignKind, CampaignSpec};

/// The best candidates listed in the report (the rest are counted in the funnel).
pub const REPORT_BEST: usize = 25;
/// Journal entries in the report, the latest ones.
pub const REPORT_JOURNAL: usize = 200;

pub struct ReportInput<'a> {
    pub campaign: &'a Campaign,
    pub versions: &'a [SpecVersion],
    pub funnel: &'a Funnel,
    pub rejections: &'a [(String, i64)],
    pub arms: &'a [Arm],
    /// Every candidate (the report picks the best).
    pub candidates: &'a [Candidate],
    /// Newest first, as the store returns them.
    pub journal: &'a [JournalEntry],
    /// When the report was written (ms).
    pub now: i64,
}

/// `YYYY-MM-DD HH:MM` (UTC).
pub fn when(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let day = secs.div_euclid(86_400) as i32;
    let t = secs.rem_euclid(86_400);
    format!(
        "{} {:02}:{:02}",
        pw_store::series::date_string(day),
        t / 3600,
        (t / 60) % 60
    )
}

fn metric(c: &Candidate, key: &str) -> Option<f64> {
    c.metrics.get(key).and_then(Value::as_f64)
}

fn num(v: Option<f64>, digits: usize) -> String {
    v.map_or_else(|| "—".into(), |v| format!("{v:.digits$}"))
}

/// Table cells hold no pipes or line breaks.
fn cell(s: &str) -> String {
    s.replace('|', "/").replace('\n', " ")
}

/// How far down the funnel a stage is (the report lists the furthest first).
fn depth(s: Stage) -> u8 {
    match s {
        Stage::Submitted => 9,
        Stage::Described => 8,
        Stage::Shortlisted => 7,
        Stage::Robust => 6,
        Stage::Local => 5,
        Stage::Screened => 4,
        Stage::Parked => 3,
        Stage::Simulated => 2,
        _ => 0,
    }
}

fn spec_summary(spec: &CampaignSpec) -> Vec<String> {
    let mut out = vec![format!(
        "{} · {} · neutralization {}, decay {}, truncation {}",
        match spec.kind {
            CampaignKind::Regular => "Regular alphas",
            CampaignKind::SuperAlpha => "SuperAlphas",
            CampaignKind::Ladder => "Operator Ladder",
        },
        spec.scope.label(),
        spec.settings.neutralization,
        spec.settings.decay,
        spec.settings.truncation
    )];
    if spec.kind == CampaignKind::Regular {
        let mix: Vec<String> = spec
            .structures
            .iter()
            .filter(|s| s.share > 0.0)
            .map(|s| {
                format!(
                    "{} {:.0}%",
                    crate::generator::structure_name(s.structure),
                    s.share * 100.0
                )
            })
            .collect();
        out.push(format!(
            "Structures {} · categories {} · datasets {}{}",
            if mix.is_empty() {
                "—".into()
            } else {
                mix.join(", ")
            },
            if spec.categories.is_empty() {
                "any".into()
            } else {
                spec.categories.join(", ")
            },
            if spec.datasets.is_empty() {
                "any".into()
            } else {
                spec.datasets.join(", ")
            },
            if spec.fields.is_empty() {
                String::new()
            } else {
                format!(" · {} chosen fields", spec.fields.len())
            }
        ));
        if let Some(t) = &spec.theme {
            out.push(format!("Theme: {}", t.label()));
        }
        if !spec.field_rules.is_empty() {
            out.push(format!("Fields: {}", spec.field_rules.label()));
        }
        if !spec.settings_plan.is_same() {
            out.push(format!("Settings: {}", spec.settings_plan.label()));
        }
    }
    let g = &spec.gates;
    out.push(format!(
        "Gates: Sharpe ≥ {}, fitness ≥ {}, turnover {}–{}, deflated Sharpe ≥ {}, self-correlation < {}{}",
        g.min_sharpe,
        g.min_fitness,
        g.min_turnover,
        g.max_turnover,
        g.min_deflated,
        g.max_self_correlation,
        g.min_positive_years
            .map(|p| format!(", positive years ≥ {:.0}%", p * 100.0))
            .unwrap_or_default()
    ));
    out.push(format!(
        "Budget: {} simulations, {} a day, {} h at most; waves of {}",
        spec.budget.sims, spec.budget.sims_per_day, spec.budget.wall_hours, spec.wave_size
    ));
    out
}

/// A campaign's report, read from the store (signed in or not: nothing goes to BRAIN).
pub fn campaign_report(store: &Store, campaign_id: &str) -> pw_store::Result<String> {
    let campaign = store.campaign(campaign_id)?;
    let versions = store.campaign_spec_versions(campaign_id)?;
    let funnel = store.funnel(campaign_id)?;
    let rejections = store.rejections_by_gate(campaign_id)?;
    let arms = store.arms(campaign_id)?;
    let candidates = store.candidates(campaign_id, &[], None)?;
    let journal = store.journal_entries(Some(campaign_id), None, 1_000)?;
    Ok(campaign_markdown(&ReportInput {
        campaign: &campaign,
        versions: &versions,
        funnel: &funnel,
        rejections: &rejections,
        arms: &arms,
        candidates: &candidates,
        journal: &journal,
        now: pw_store::now_ms(),
    }))
}

/// The report as Markdown.
pub fn campaign_markdown(r: &ReportInput<'_>) -> String {
    let c = r.campaign;
    let mut md = String::new();
    let _ = writeln!(md, "# Campaign report: {}\n", c.name);
    if !c.objective.is_empty() {
        let _ = writeln!(md, "> {}\n", c.objective);
    }
    let _ = writeln!(md, "- Status: {}", c.status.as_str());
    if let Some(reason) = &c.stop_reason {
        let _ = writeln!(md, "- Stopped because: {reason}");
    }
    let current = r
        .versions
        .iter()
        .find(|v| v.version == c.spec_version)
        .and_then(|v| CampaignSpec::from_value(&v.spec).ok());
    if let Some(spec) = &current {
        let _ = writeln!(
            md,
            "- Simulations: {} of {} ({:.0}%) in {} wave(s)",
            c.sims_used,
            spec.budget.sims,
            100.0 * c.sims_used as f64 / spec.budget.sims.max(1) as f64,
            c.waves
        );
    } else {
        let _ = writeln!(md, "- Simulations: {} in {} wave(s)", c.sims_used, c.waves);
    }
    let _ = writeln!(md, "- Created: {}", when(c.created_at));
    if let Some(t) = c.started_at {
        let _ = writeln!(md, "- Started: {}", when(t));
    }
    if let Some(t) = c.finished_at {
        let _ = writeln!(md, "- Finished: {}", when(t));
    }
    let _ = writeln!(md, "- Spec version in force: v{}", c.spec_version);
    let _ = writeln!(md, "- Report written: {} (UTC)", when(r.now));

    // The funnel, in stage order, and where candidates fell out.
    let _ = writeln!(md, "\n## Funnel\n");
    let total: i64 = r.funnel.values().sum();
    let _ = writeln!(md, "{total} candidate(s).\n");
    let _ = writeln!(md, "| Stage | Candidates |\n| --- | ---: |");
    for st in Stage::ALL {
        if let Some(n) = r.funnel.get(st.as_str()) {
            let _ = writeln!(md, "| {} | {n} |", st.as_str());
        }
    }
    if !r.rejections.is_empty() {
        let _ = writeln!(md, "\n### Rejected at\n");
        let _ = writeln!(md, "| Gate | Candidates |\n| --- | ---: |");
        let mut rej = r.rejections.to_vec();
        rej.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (g, n) in rej {
            let _ = writeln!(md, "| {} | {n} |", cell(&g));
        }
    }

    // The best candidates: the furthest down the funnel first, then by score and Sharpe.
    let mut best: Vec<&Candidate> = r.candidates.iter().filter(|c| depth(c.stage) >= 4).collect();
    best.sort_by(|a, b| {
        depth(b.stage)
            .cmp(&depth(a.stage))
            .then(
                b.score
                    .unwrap_or(f64::MIN)
                    .total_cmp(&a.score.unwrap_or(f64::MIN)),
            )
            .then(
                metric(b, "sharpe")
                    .unwrap_or(f64::MIN)
                    .total_cmp(&metric(a, "sharpe").unwrap_or(f64::MIN)),
            )
    });
    let _ = writeln!(md, "\n## Best candidates\n");
    if best.is_empty() {
        let _ = writeln!(md, "None passed the screening gates.");
    } else {
        if best.len() > REPORT_BEST {
            let _ = writeln!(md, "The best {REPORT_BEST} of {}.\n", best.len());
        }
        let _ = writeln!(
            md,
            "| Alpha | Stage | Sharpe | Fitness | Turnover | Score | Expression |\n| --- | --- | ---: | ---: | ---: | ---: | --- |"
        );
        for c in best.iter().take(REPORT_BEST) {
            let _ = writeln!(
                md,
                "| {} | {} | {} | {} | {} | {} | `{}` |",
                c.alpha_id.as_deref().unwrap_or("—"),
                c.stage.as_str(),
                num(metric(c, "sharpe"), 2),
                num(metric(c, "fitness"), 2),
                num(metric(c, "turnover").map(|t| t * 100.0), 1) + "%",
                num(c.score, 2),
                cell(&c.expression)
            );
        }
        let described: Vec<&&Candidate> = best
            .iter()
            .take(REPORT_BEST)
            .filter(|c| c.description.as_deref().is_some_and(|d| !d.trim().is_empty()))
            .collect();
        if !described.is_empty() {
            let _ = writeln!(md, "\n### Descriptions\n");
            for c in described {
                let _ = writeln!(
                    md,
                    "**{}** · `{}`\n\n{}\n",
                    c.alpha_id.as_deref().unwrap_or(&c.id),
                    c.expression,
                    c.description.as_deref().unwrap_or_default().trim()
                );
            }
        }
    }

    // What the bandit learned: the arms tried most, with their successes.
    if !r.arms.is_empty() {
        let mut arms: Vec<&Arm> = r.arms.iter().collect();
        arms.sort_by(|a, b| b.pulls.cmp(&a.pulls).then(a.arm.cmp(&b.arm)));
        let _ = writeln!(md, "\n## What was tried\n");
        let _ = writeln!(
            md,
            "Ideas (archetype or grammar shape, and data category) by tries; a success is a candidate that passed the local gates.\n"
        );
        let _ = writeln!(md, "| Idea | Successes | Tries |\n| --- | ---: | ---: |");
        for a in arms.iter().take(20) {
            let _ = writeln!(md, "| {} | {} | {} |", cell(&a.arm), a.rewards, a.pulls);
        }
    }

    // Every version of the spec, the reason it changed, and what it said.
    let _ = writeln!(md, "\n## Spec versions\n");
    for v in r.versions {
        let reason = if v.reason.is_empty() { "initial" } else { &v.reason };
        let _ = writeln!(md, "### v{} · {} · {}\n", v.version, when(v.created_at), reason);
        match CampaignSpec::from_value(&v.spec) {
            Ok(spec) => {
                for line in spec_summary(&spec) {
                    let _ = writeln!(md, "- {line}");
                }
            }
            Err(_) => {
                let _ = writeln!(md, "- (a spec this version of Pitwall does not read)");
            }
        }
        let _ = writeln!(md);
    }
    if let Some(v) = r.versions.iter().find(|v| v.version == c.spec_version) {
        let _ = writeln!(
            md,
            "<details><summary>The spec in force, as JSON</summary>\n\n```json\n{}\n```\n\n</details>",
            serde_json::to_string_pretty(&v.spec).unwrap_or_default()
        );
    }

    // The journal, oldest first.
    if !r.journal.is_empty() {
        let _ = writeln!(md, "\n## Journal\n");
        if r.journal.len() > REPORT_JOURNAL {
            let _ = writeln!(
                md,
                "The latest {REPORT_JOURNAL} of {} entries.\n",
                r.journal.len()
            );
        }
        let _ = writeln!(md, "| When | Who | What |\n| --- | --- | --- |");
        for j in r.journal.iter().take(REPORT_JOURNAL).rev() {
            let _ = writeln!(
                md,
                "| {} | {} | {} |",
                when(j.at),
                cell(&j.actor),
                cell(&j.message)
            );
        }
    }
    md
}

#[cfg(test)]
mod tests {
    use super::*;
    use pw_store::campaigns::RunStatus;
    use serde_json::json;

    fn candidate(id: &str, stage: Stage, sharpe: f64, description: Option<&str>) -> Candidate {
        Candidate {
            id: id.into(),
            campaign_id: "k".into(),
            spec_version: 1,
            wave: 1,
            arm: "a".into(),
            archetype_id: None,
            archetype_version: None,
            expression: format!("rank({id})"),
            canonical_hash: None,
            family_hash: None,
            structure: Some("singleField".into()),
            fields: vec![],
            settings: json!({}),
            request_hash: id.into(),
            rationale: String::new(),
            origin: "generator".into(),
            parent_id: None,
            stage,
            reject_gate: None,
            trial_id: None,
            alpha_id: Some(format!("A{id}")),
            metrics: json!({"sharpe": sharpe, "fitness": 1.1, "turnover": 0.12}),
            score: Some(sharpe),
            description: description.map(str::to_string),
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn the_report_reads_the_records_in_order() {
        let campaign = Campaign {
            id: "k".into(),
            mission_id: None,
            hypothesis_id: None,
            name: "GBR analyst".into(),
            objective: "Distinct analyst alphas".into(),
            kind: "regular".into(),
            status: RunStatus::Completed,
            spec_version: 2,
            seed: 1,
            task_id: None,
            sims_used: 40,
            waves: 4,
            stop_reason: Some("budget used".into()),
            deleted_at: None,
            created_at: 0,
            updated_at: 0,
            started_at: Some(60_000),
            finished_at: Some(3_600_000),
        };
        let mut spec = CampaignSpec::default();
        spec.budget.sims = 50;
        let v1 = SpecVersion {
            version: 1,
            spec: spec.to_value(),
            spec_hash: "h1".into(),
            reason: "initial".into(),
            created_at: 0,
        };
        spec.budget.sims = 80;
        let v2 = SpecVersion {
            version: 2,
            spec: spec.to_value(),
            spec_hash: "h2".into(),
            reason: "a wider search".into(),
            created_at: 120_000,
        };
        let funnel: Funnel = [("rejected".to_string(), 30), ("shortlisted".to_string(), 2)].into();
        let candidates = vec![
            candidate("x", Stage::Local, 1.4, None),
            candidate("y", Stage::Shortlisted, 1.6, Some("Idea: revisions lead prices.")),
            candidate("z", Stage::Rejected, 2.5, None),
        ];
        let md = campaign_markdown(&ReportInput {
            campaign: &campaign,
            versions: &[v1, v2],
            funnel: &funnel,
            rejections: &[("sharpe".into(), 20), ("turnover".into(), 10)],
            arms: &[],
            candidates: &candidates,
            journal: &[],
            now: 0,
        });
        assert!(md.starts_with("# Campaign report: GBR analyst"));
        assert!(md.contains("- Simulations: 40 of 80 (50%) in 4 wave(s)"));
        assert!(md.contains("| sharpe | 20 |"));
        // The shortlisted one first, the rejected one not at all.
        let y = md.find("| Ay |").unwrap();
        let x = md.find("| Ax |").unwrap();
        assert!(y < x);
        assert!(!md.contains("| Az |"));
        assert!(md.contains("Idea: revisions lead prices."));
        assert!(md.contains("### v2 · 1970-01-01 00:02 · a wider search"));
        assert!(md.contains("80 simulations"));
    }
}
