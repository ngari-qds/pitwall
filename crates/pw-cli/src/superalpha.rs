//! `pitwall super`: the SuperAlpha lab from the command line, the same as the Workbench's.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use pw_auto::race;
use pw_auto::superalpha::{self, Sweep};
use pw_brain::SimulationKind;
use serde_json::json;

use crate::race::{catalog, overrides, race_failure};
use crate::{Env, Outcome, ScopeArgs, SelectionArgs, SuperCommand, failure, signed_in};

type Res = Result<Outcome, Outcome>;

fn expand(a: &SelectionArgs) -> Result<Vec<String>, Outcome> {
    let mut vars: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for v in &a.vars {
        let (k, list) = v
            .split_once('=')
            .ok_or_else(|| failure(anyhow::anyhow!("--var takes name=v1,v2, not {v}")))?;
        vars.insert(
            k.trim().to_string(),
            list.split(',')
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect(),
        );
    }
    let pairs: Vec<Vec<String>> = a
        .pairs
        .iter()
        .map(|p| p.split(',').map(|x| x.trim().to_string()).collect())
        .collect();
    let e = superalpha::expand(&a.selections, &vars, &pairs, superalpha::MAX_EXPANSION);
    if let Some(err) = e.error {
        return Err(failure(anyhow::anyhow!(err)));
    }
    Ok(e.expressions)
}

fn settings(ctx: &crate::Ctx, scope: &ScopeArgs, set: &[String]) -> Result<pw_brain::Settings, Outcome> {
    race::settings_for_kind(
        &ctx.store,
        SimulationKind::Super,
        scope.instrument.as_deref(),
        scope.region.as_deref(),
        scope.delay,
        scope.universe.as_deref(),
        &overrides(set)?,
    )
    .map_err(race_failure)
}

pub async fn run(env: &Env, c: &SuperCommand) -> Res {
    match c {
        SuperCommand::Vocab => {
            let v = superalpha::vocabulary();
            let mut s = String::from("Selection properties:\n");
            for a in &v.attributes {
                let _ = writeln!(s, "  {:<18} {:<8} {}  ({})", a.name, a.kind, a.example, a.help);
            }
            let _ = writeln!(
                s,
                "Combo statistics (generate_stats(alpha).…): {}",
                v.stats.join(", ")
            );
            let _ = write!(
                s,
                "A selection needs at least {} alphas; at most {} SuperAlphas run at once.",
                v.min_components, v.max_concurrent
            );
            Ok(Outcome::ok(s, json!(v)))
        }
        SuperCommand::Expand { selections } => {
            let list = expand(selections)?;
            let options = pw_fx::CheckOptions {
                scope: pw_fx::Scope::Selection,
                ..Default::default()
            };
            let mut s = String::new();
            let mut rows = Vec::new();
            for e in &list {
                let r = pw_fx::check(e, &pw_fx::NoCatalog, &options);
                let ok = r.is_simulatable();
                let _ = writeln!(s, "{} {e}", if ok { "ok " } else { "ERR" });
                rows.push(json!({ "selection": e, "ok": ok }));
            }
            Ok(Outcome::ok(s.trim_end(), json!({ "selections": rows })))
        }
        SuperCommand::Count {
            selections,
            scope,
            set,
        } => {
            let ctx = signed_in(env).await?;
            let list = expand(selections)?;
            let settings = settings(&ctx, scope, set)?;
            let counts = superalpha::count_selections(&ctx.session, &ctx.governor, &settings, &list)
                .await
                .map_err(|e| failure(anyhow::anyhow!("{e}")))?;
            ctx.flush_calls();
            let mut s = format!(
                "{}·D{} · selection limit {} · {}\n",
                settings.region,
                settings.delay,
                settings.selection_limit.map_or("—".into(), |l| l.to_string()),
                settings.selection_handling.as_deref().unwrap_or("POSITIVE")
            );
            for c in &counts {
                let _ = writeln!(
                    s,
                    "{:>5} {} {}{}",
                    c.count.map_or("?".into(), |n| n.to_string()),
                    if c.usable { "usable" } else { "thin  " },
                    c.selection,
                    if c.message.is_empty() {
                        String::new()
                    } else {
                        format!("  ({})", c.message)
                    }
                );
            }
            Ok(Outcome::ok(s.trim_end(), json!({ "counts": counts })))
        }
        SuperCommand::OsRerun { alpha } => {
            let ctx = signed_in(env).await?;
            let r = pw_auto::overfit::run(&ctx.session, &ctx.governor, &ctx.store, alpha, None)
                .await
                .map_err(|e| failure(anyhow::anyhow!("{e}")))?;
            ctx.flush_calls();
            let verdict = match (r.value, r.passed) {
                (None, _) => "not judged".to_string(),
                (Some(v), true) => format!("the gain holds out of sample (keeps {:.0}%)", v * 100.0),
                (Some(v), false) => format!("the gain disappears out of sample (keeps {:.0}%)", v * 100.0),
            };
            let s = format!("{alpha}: {verdict}\n{}", r.detail);
            let mut out = Outcome::ok(s, json!(r));
            if !r.passed {
                out.code = crate::EXIT_FAILURE;
            }
            Ok(out)
        }
        SuperCommand::Run {
            selections,
            combos,
            universes,
            neutralizations,
            scope,
            set,
            usable_only,
            label,
            dry_run,
        } => {
            let ctx = signed_in(env).await?;
            let mut list = expand(selections)?;
            let settings = settings(&ctx, scope, set)?;
            if *usable_only {
                let counts = superalpha::count_selections(&ctx.session, &ctx.governor, &settings, &list)
                    .await
                    .map_err(|e| failure(anyhow::anyhow!("{e}")))?;
                list = counts
                    .into_iter()
                    .filter(|c| c.usable)
                    .map(|c| c.selection)
                    .collect();
            }
            let sweep = Sweep {
                universes: universes.clone(),
                neutralizations: neutralizations.clone(),
            };
            let grid = superalpha::grid(&list, combos, &sweep, &settings, label.as_deref());
            if grid.is_empty() {
                return Err(failure(anyhow::anyhow!("no selection left to simulate")));
            }
            if *dry_run {
                ctx.flush_calls();
                return Ok(Outcome::ok(
                    format!(
                        "{} SuperAlpha(s) would be queued: {} selection(s) × {} combo(s) × the sweep. Each is one simulation; at most 3 run at once.",
                        grid.len(),
                        list.len(),
                        combos.len().max(1)
                    ),
                    json!({ "requests": grid }),
                ));
            }
            let cat = catalog(&ctx);
            let queued = race::queue_manual(&ctx.store, cat.as_ref(), &grid, false).map_err(race_failure)?;
            ctx.flush_calls();
            let sent = queued.iter().filter(|q| q.job_id.is_some()).count();
            let reused = queued.iter().filter(|q| q.reused.is_some()).count();
            let errors: Vec<&str> = queued.iter().filter_map(|q| q.error.as_deref()).collect();
            let mut s = format!("Queued {sent} SuperAlpha(s); {reused} reused from earlier runs.");
            for e in errors.iter().take(5) {
                let _ = write!(s, "\n  not queued: {e}");
            }
            s.push_str("\nFollow them with `pitwall queue` or in the app.");
            Ok(Outcome::ok(s, json!({ "queued": queued })))
        }
    }
}
