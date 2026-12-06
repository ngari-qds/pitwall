//! `pitwall hypothesis …`: the research ledger from the command line.

use std::fmt::Write as _;

use pw_store::ledger::{Horizon, HypothesisDraft, HypothesisStatus};
use pw_store::research::TrialScope;
use serde_json::json;

use crate::{Env, HypothesisArgs, HypothesisCommand, Outcome, failure, signed_in};

type Res = Result<Outcome, Outcome>;

fn err(e: impl std::fmt::Display) -> Outcome {
    failure(anyhow::anyhow!("{e}"))
}

fn apply(d: &mut HypothesisDraft, a: &HypothesisArgs) -> Result<(), Outcome> {
    let set = |t: &mut String, v: &Option<String>| {
        if let Some(v) = v {
            *t = v.clone();
        }
    };
    set(&mut d.title, &a.title);
    set(&mut d.idea, &a.idea);
    set(&mut d.mechanism, &a.mechanism);
    set(&mut d.counterparty, &a.counterparty);
    set(&mut d.data_rationale, &a.data);
    set(&mut d.kill_criteria, &a.kill);
    if let Some(s) = &a.sign {
        d.expected_sign = Some(match s.trim() {
            "+" | "+1" | "1" | "positive" => 1,
            "-" | "-1" | "negative" => -1,
            other => return Err(err(format!("--sign is + or -, not {other}"))),
        });
    }
    if let Some(h) = &a.horizon {
        d.horizon_class = Some(match h.trim() {
            "fast" => Horizon::Fast,
            "medium" => Horizon::Medium,
            "slow" => Horizon::Slow,
            other => return Err(err(format!("--horizon is fast, medium or slow, not {other}"))),
        });
    }
    if a.turnover.is_some() {
        d.expected_turnover_band = a.turnover.clone();
    }
    if !a.scope.is_empty() {
        d.scope = a.scope.clone();
    }
    if a.budget.is_some() {
        d.budget_sims = a.budget;
    }
    if a.test_period.is_some() {
        d.test_period = a.test_period.clone();
    }
    Ok(())
}

fn fmt_sharpe(x: Option<f64>) -> String {
    x.map_or("—".into(), |v| format!("{v:.2}"))
}

pub async fn run(env: &Env, cmd: &HypothesisCommand) -> Res {
    let ctx = signed_in(env).await?;
    let store = &ctx.store;
    let show = |id: &str| -> Res {
        let v = store.hypothesis_view(id).map_err(err)?;
        let h = &v.hypothesis;
        let mut s = format!(
            "{} ({}{})\n{}\n",
            h.draft.title,
            h.status.as_str(),
            if h.unsealed_at.is_some() {
                ", unsealed"
            } else if h.sealed_at.is_some() {
                ", sealed"
            } else {
                ""
            },
            h.id
        );
        for (label, text) in [
            ("Idea", &h.draft.idea),
            ("Mechanism", &h.draft.mechanism),
            ("Counterparty", &h.draft.counterparty),
            ("Kill when", &h.draft.kill_criteria),
        ] {
            if !text.trim().is_empty() {
                let _ = writeln!(s, "{label}: {text}");
            }
        }
        let _ = writeln!(
            s,
            "Trials: {} ({} selection, {} done, {} after the unseal) of a budget of {}{}",
            v.counts.total,
            v.counts.selection,
            v.counts.done,
            v.counts.post_unseal,
            h.draft.budget_sims.map_or("—".into(), |b| b.to_string()),
            if v.over_budget { " — over budget" } else { "" }
        );
        if !v.missing_for_seal.is_empty() {
            let _ = writeln!(s, "Before sealing, add: {}", v.missing_for_seal.join(", "));
        }
        if let Some(i) = &v.integrity {
            let _ = writeln!(
                s,
                "Best: {} Sharpe {:.2}; deflated {:.0}% (luck benchmark {:.2}, {:.1} effective tries); PSR(0) {:.0}%{}",
                i.alpha_id.as_deref().unwrap_or(&i.best_trial),
                i.sharpe,
                i.deflated * 100.0,
                i.luck_benchmark,
                i.effective_trials,
                i.psr_zero * 100.0,
                i.pbo
                    .map_or(String::new(), |p| format!("; PBO {:.0}%", p * 100.0))
            );
        }
        for t in v.trials.iter().take(20) {
            let _ = writeln!(
                s,
                "  {} {:<9} {:<9} Sharpe {:>5}  {}{}",
                t.id,
                t.kind,
                t.state,
                fmt_sharpe(t.sharpe),
                t.expression.replace('\n', " "),
                if t.filed { "  (filed)" } else { "" }
            );
        }
        for d in &v.decisions {
            let _ = writeln!(s, "  decision: {} — {}", d.kind, d.rationale);
        }
        Ok(Outcome::ok(s.trim_end(), json!(v)))
    };
    match cmd {
        HypothesisCommand::List => {
            let o = store.ledger_overview().map_err(err)?;
            let mut s = String::new();
            for c in &o.hypotheses {
                let h = &c.hypothesis;
                let _ = writeln!(
                    s,
                    "{:<26} {:<9} {:>3}/{:<4} best {:>5}  {}",
                    h.id,
                    h.status.as_str(),
                    c.counts.total,
                    h.draft.budget_sims.map_or("—".into(), |b| b.to_string()),
                    fmt_sharpe(c.best_sharpe),
                    h.draft.title
                );
            }
            let _ = write!(
                s,
                "{} trial(s) wait to be filed (`pitwall hypothesis unfiled`).",
                o.unfiled
            );
            Ok(Outcome::ok(s, json!(o)))
        }
        HypothesisCommand::New(a) => {
            let mut d = HypothesisDraft::default();
            apply(&mut d, a)?;
            let id = store.create_hypothesis(&d).map_err(err)?;
            show(&id)
        }
        HypothesisCommand::Show { id } => show(id),
        HypothesisCommand::Edit { id, args } => {
            let mut d = store.hypothesis(id).map_err(err)?.draft;
            apply(&mut d, args)?;
            store.update_hypothesis(id, &d).map_err(err)?;
            show(id)
        }
        HypothesisCommand::Seal { id, why } => {
            store.seal_hypothesis(id, why).map_err(err)?;
            show(id)
        }
        HypothesisCommand::Unseal { id, why } => {
            store.unseal_hypothesis(id, why).map_err(err)?;
            show(id)
        }
        HypothesisCommand::Decide {
            id,
            decision,
            why,
            trials,
        } => {
            let status = match decision.as_str() {
                "activate" => HypothesisStatus::Active,
                "park" => HypothesisStatus::Parked,
                "kill" => HypothesisStatus::Killed,
                "graduate" => HypothesisStatus::Graduated,
                other => {
                    return Err(err(format!(
                        "decide activate, park, kill or graduate, not {other}"
                    )));
                }
            };
            store
                .set_hypothesis_status(id, status, why, trials)
                .map_err(err)?;
            show(id)
        }
        HypothesisCommand::Note { id, text } => {
            store.add_note(Some(id), None, text).map_err(err)?;
            show(id)
        }
        HypothesisCommand::Unfiled { limit } => {
            let rows = store.ledger_trials(&TrialScope::Unfiled, *limit).map_err(err)?;
            let mut s = String::new();
            for t in &rows {
                let _ = writeln!(
                    s,
                    "{} {:<9} Sharpe {:>5}  {}",
                    t.id,
                    t.state,
                    fmt_sharpe(t.sharpe),
                    t.expression.replace('\n', " ")
                );
            }
            if rows.is_empty() {
                s.push_str("Nothing to file.");
            }
            Ok(Outcome::ok(s.trim_end(), json!(rows)))
        }
        HypothesisCommand::File { id, trials, why } => {
            let n = store.file_trials(trials, id, why).map_err(err)?;
            Ok(Outcome::ok(
                format!("Filed {n} trial(s) under {id}."),
                json!({ "filed": n }),
            ))
        }
        HypothesisCommand::Delete { id } => {
            store.delete_hypothesis(id).map_err(err)?;
            Ok(Outcome::ok(format!("Deleted {id}."), json!({ "deleted": id })))
        }
    }
}
