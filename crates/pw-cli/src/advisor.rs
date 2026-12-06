//! `rulebook show|stale|edit|reset|export` and `advisor`: the rules as data, and the Setup Sheet.

use std::fmt::Write as _;

use pw_auto::advisor;
use serde_json::{Value, json};

use crate::catalog::chosen_scopes;
use crate::{Env, Outcome, RulebookCommand, ScopeArgs, failure, signed_in};

type Res = Result<Outcome, Outcome>;

fn fail(e: impl std::fmt::Display) -> Outcome {
    failure(anyhow::anyhow!("{e}"))
}

pub async fn rulebook(env: &Env, cmd: &RulebookCommand) -> Res {
    let ctx = signed_in(env).await?;
    let consultant = match ctx.session.state() {
        pw_session::SessionState::Active(a) => {
            a.permissions.iter().any(|p| p.eq_ignore_ascii_case("CONSULTANT"))
        }
        _ => false,
    };
    let out = match cmd {
        RulebookCommand::Show => {
            let v = advisor::rulebook_view(&ctx.store, consultant).map_err(fail)?;
            let mut s = format!(
                "Rulebook {} · {} edit(s) of yours\n",
                v.book.version,
                v.edits.len()
            );
            for t in &v.book.thresholds {
                let mut when = Vec::new();
                if !t.regions.is_empty() {
                    when.push(t.regions.join("/"));
                }
                if let Some(d) = t.delay {
                    when.push(format!("D{d}"));
                }
                if let Some(c) = t.consultant {
                    when.push(if c { "consultants".into() } else { "users".into() });
                }
                let _ = writeln!(
                    s,
                    "  {:<28} {:<20} {} {:<6} {:<22} {}",
                    t.id,
                    t.check,
                    t.op.symbol(),
                    t.value,
                    when.join(" "),
                    t.source
                );
            }
            for p in &v.book.priors {
                let _ = writeln!(s, "  prior:{:<22} {}", p.category, p.neutralization.join(" > "));
            }
            for e in &v.skipped {
                let _ = writeln!(s, "  skipped edit: {e}");
            }
            Ok(Outcome::ok(s.trim_end(), json!({ "rulebook": v })))
        }
        RulebookCommand::Stale => {
            let v = advisor::rulebook_view(&ctx.store, consultant).map_err(fail)?;
            let mut s = String::new();
            for st in &v.stale {
                let _ = writeln!(
                    s,
                    "{:<28} {:<20} rulebook {:<6} BRAIN {:<6} in {}·D{} ({} alpha(s))",
                    st.rule.id,
                    st.rule.check,
                    st.rule.rulebook,
                    st.rule.brain,
                    st.region,
                    st.delay,
                    st.alphas
                );
            }
            if v.stale.is_empty() {
                s.push_str("Nothing stale: every limit BRAIN's checks reported matches the rulebook.");
            } else {
                s.push_str("`pitwall rulebook edit ID VALUE --reason …` brings an entry in line.");
            }
            Ok(Outcome::ok(s.trim_end(), json!({ "stale": v.stale })))
        }
        RulebookCommand::Edit { id, value, reason } => {
            let v: Value = serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.clone()));
            let e = advisor::edit_rule(&ctx.store, id, &v, reason).map_err(fail)?;
            Ok(Outcome::ok(format!("{id} is now {v}."), json!({ "edit": e })))
        }
        RulebookCommand::Reset { id, reason } => {
            let e = advisor::edit_rule(&ctx.store, id, &Value::Null, reason).map_err(fail)?;
            Ok(Outcome::ok(
                format!("{id} is back to the shipped value."),
                json!({ "edit": e }),
            ))
        }
        RulebookCommand::Export => {
            let (book, _, _) = advisor::rulebook(&ctx.store).map_err(fail)?;
            let toml = book.to_toml().map_err(fail)?;
            Ok(Outcome::ok(toml.trim_end(), json!({ "toml": toml })))
        }
    };
    ctx.flush_calls();
    out
}

pub async fn sheet(env: &Env, dataset: &str, scope: &ScopeArgs, run: bool) -> Res {
    let ctx = signed_in(env).await?;
    let scopes = chosen_scopes(env, &ctx, scope).await?;
    let Some(sc) = scopes
        .iter()
        .find(|s| {
            ctx.store
                .dataset_ids(s)
                .map(|d| d.iter().any(|x| x == dataset))
                .unwrap_or(false)
        })
        .cloned()
    else {
        return Err(fail(format!("{dataset} is not listed in {}", scope.describe())));
    };
    let cat = crate::race::catalog(&ctx);
    let mut s = String::new();
    if run {
        let q = advisor::run_experiment(&ctx.store, cat.as_ref(), dataset, &sc).map_err(fail)?;
        let n = q.iter().filter(|x| x.trial_id.is_some()).count();
        let _ = writeln!(s, "Queued {n} advisor simulation(s); `pitwall run` sends them.");
    }
    let sheet = advisor::setup_sheet(&ctx.store, cat.as_ref(), dataset, &sc).map_err(fail)?;
    let _ = writeln!(
        s,
        "Setup Sheet · {} · {} · {}",
        sheet.dataset,
        sheet.category.as_deref().unwrap_or("-"),
        sheet.scope
    );
    for r in &sheet.rows {
        let basis: Vec<String> = r.basis.iter().map(|b| format!("{b:?}").to_uppercase()).collect();
        let _ = writeln!(
            s,
            "  {:<16} {:<26} {:<14} {:<6} {}",
            r.label,
            r.value,
            basis.join("+"),
            r.confidence,
            r.reason
        );
    }
    if !sheet.dont_tune.is_empty() {
        let _ = writeln!(s, "Don't tune: {}", sheet.dont_tune.join("; "));
    }
    for n in sheet.rules.iter().chain(&sheet.notes) {
        let _ = writeln!(s, "  · {n}");
    }
    for y in &sheet.yours {
        let _ = writeln!(s, "  yours: {y}");
    }
    if let Some(e) = &sheet.experiment {
        let _ = writeln!(
            s,
            "Experiment on {} ({}): {} simulation(s) still to run. {}",
            e.field,
            e.neutralizations.join(", "),
            e.cost,
            e.decision
                .as_ref()
                .map(|d| d.reason.clone())
                .unwrap_or_else(|| "Decides once every cell has a result.".into())
        );
    }
    ctx.flush_calls();
    Ok(Outcome::ok(s.trim_end(), json!({ "sheet": sheet })))
}
