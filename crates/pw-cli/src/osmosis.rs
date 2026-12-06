//! `pitwall osmosis …`: compare allocation methods, keep plans, apply them.

use std::fmt::Write as _;

use pw_auto::osmosis::{self, Comparison, Options};
use pw_store::catalog::ScopeKey;
use serde_json::json;

use crate::{Env, OsmosisArgs, OsmosisCommand, Outcome, failure, signed_in};

type Res = Result<Outcome, Outcome>;

fn err(e: impl std::fmt::Display) -> Outcome {
    failure(anyhow::anyhow!("{e}"))
}

fn options(a: &OsmosisArgs) -> Options {
    let mut o = Options {
        max_change: a.max_change.clamp(0.0, 1.0),
        include_super: a.include_super,
        ..Options::default()
    };
    o.constraints.max_weight = a.max_weight.clamp(0.05, 1.0);
    if a.no_prune {
        o.constraints.prune_drawdown_corr = None;
    }
    o.constraints.max_alphas = a.alphas;
    o.pick = a.pick;
    o.max_correlation = a.max_correlation.map(|r| r.clamp(0.05, 0.99));
    o
}

/// The scope the flags pick among those holding submitted alphas (the largest when several match).
fn scope(store: &pw_store::Store, a: &OsmosisArgs) -> Result<ScopeKey, Outcome> {
    held_scope(store, &a.scope)
}

fn held_scope(store: &pw_store::Store, a: &crate::ScopeArgs) -> Result<ScopeKey, Outcome> {
    let held: Vec<ScopeKey> = store
        .osmosis_scopes(pw_sync::pnl::PNL)
        .map_err(err)?
        .into_iter()
        .map(|s| s.scope)
        .collect();
    if held.is_empty() {
        return Err(err(
            "no submitted alphas mirrored; run `pitwall sync alphas --status ACTIVE` first",
        ));
    }
    a.pick(&held, "scope with submitted alphas")
}

/// A method's kind (`optimised2y`, `hrp`…), lower-cased.
fn kind(method: &impl serde::Serialize) -> Option<String> {
    serde_json::to_value(method)
        .ok()?
        .get("kind")?
        .as_str()
        .map(str::to_lowercase)
}

fn pct(x: Option<f64>) -> String {
    x.map(|v| format!("{:.0}%", v * 100.0))
        .unwrap_or_else(|| "—".into())
}

fn num(x: Option<f64>) -> String {
    x.map(|v| format!("{v:.2}")).unwrap_or_else(|| "—".into())
}

fn table(c: &Comparison) -> String {
    let mut s = format!(
        "{} · {} submitted alpha(s){} · {} points held now · next lock {}\n\n",
        c.label,
        c.alphas.len(),
        if c.missing_pnl.is_empty() {
            String::new()
        } else {
            format!(", {} without daily PnL", c.missing_pnl.len())
        },
        c.current_total,
        c.next_lock
    );
    let _ = writeln!(
        s,
        "   {:<46} {:>7} {:>7} {:>7} {:>7} {:>6}",
        "method", "window", "recent", "test", "eq.risk", "moves"
    );
    for (i, r) in c.results.iter().enumerate() {
        let mark = if Some(i) == c.recommended { "*" } else { " " };
        match &r.allocation {
            Some(a) => {
                let d = &a.diagnostics;
                let _ = writeln!(
                    s,
                    "{mark}{i:<2}{:<46} {:>7} {:>7} {:>7} {:>7} {:>6}",
                    r.label,
                    num(Some(d.sharpe)),
                    num(r.recent_sharpe),
                    num(d.test_sharpe),
                    num(d.baseline_test_sharpe),
                    pct(r.moved)
                );
            }
            None => {
                let _ = writeln!(
                    s,
                    " {i:<2}{:<46} cannot allocate: {}",
                    r.label,
                    r.error.clone().unwrap_or_default()
                );
            }
        }
    }
    s.push_str("\nSharpe: window = the last two years, recent = the last six months, test = the optimised method's held-out six months.\n");
    for w in &c.why {
        let _ = writeln!(s, "* {w}");
    }
    s
}

pub async fn run(env: &Env, cmd: &OsmosisCommand) -> Res {
    let ctx = signed_in(env).await?;
    let store = &ctx.store;
    match cmd {
        OsmosisCommand::Frontier { scope, include_super } => {
            let key = held_scope(store, scope)?;
            let f = osmosis::frontier(store, &key, *include_super).map_err(err)?;
            let Some(f) = f else {
                return Ok(Outcome::ok(
                    "Too little shared daily PnL: the frontier needs at least two alphas sharing 60 days (`pitwall sync pnl`).",
                    json!(null),
                ));
            };
            let mut s = format!("{} alphas over {} shared days\n", f.ids.len(), f.days);
            if let Some(t) = &f.tangency {
                let _ = writeln!(s, "Tangency (highest Sharpe): Sharpe {:.2}", t.sharpe);
                let mut w: Vec<(&String, f64)> = f
                    .ids
                    .iter()
                    .zip(t.weights.iter().copied())
                    .filter(|(_, w)| *w > 0.005)
                    .collect();
                w.sort_by(|a, b| b.1.total_cmp(&a.1));
                for (id, x) in w.iter().take(12) {
                    let _ = writeln!(s, "  {id:<12} {:>5.1}%", x * 100.0);
                }
            }
            if let Some(e) = &f.equal_weight {
                let _ = writeln!(s, "Equal weight: Sharpe {:.2}", e.sharpe);
            }
            let _ = writeln!(s, "Best n, added greedily:");
            for b in &f.best_n {
                let _ = writeln!(s, "  {:>2}. {:<12} book Sharpe {:.2}", b.n, b.added, b.sharpe);
            }
            Ok(Outcome::ok(s.trim_end(), json!(f)))
        }
        OsmosisCommand::Scopes => {
            let scopes = store.osmosis_scopes(pw_sync::pnl::PNL).map_err(err)?;
            let mut s = String::new();
            for x in &scopes {
                let _ = writeln!(
                    s,
                    "{:<28} {:>4} submitted · {:>4} with daily PnL · {:>6} points held",
                    x.label, x.alphas, x.with_pnl, x.current_points
                );
            }
            if scopes.is_empty() {
                s.push_str("No submitted alphas mirrored. Run `pitwall alphas sync` first.");
            } else if scopes.iter().any(|x| x.with_pnl < x.alphas) {
                s.push_str("\nAlphas without daily PnL are left out of every method; `pitwall alphas pnl` fetches it.");
            }
            Ok(Outcome::ok(s.trim_end(), json!(scopes)))
        }
        OsmosisCommand::Compare { args, explain } => {
            let c = osmosis::compare(store, &scope(store, args)?, &options(args)).map_err(err)?;
            let mut human = table(&c);
            let mut explanation = None;
            if *explain {
                let (crew, who) = pw_auto::connect_crew(ctx.store.clone(), &crate::research::keys(env)).await;
                explanation = crew.explain_osmosis(&osmosis::facts(&c)).await;
                match &explanation {
                    Some(text) => {
                        let _ = write!(human, "\nTeam Principal ({who}):\n{text}");
                    }
                    None => {
                        let _ = write!(
                            human,
                            "\nNo AI explanation ({}); the reasons above stand.",
                            crew.answered_by()
                        );
                    }
                }
            }
            Ok(Outcome::ok(
                human.trim_end(),
                json!({ "comparison": c, "explanation": explanation }),
            ))
        }
        OsmosisCommand::Plan { args, method } => {
            let o = options(args);
            let c = osmosis::compare(store, &scope(store, args)?, &o).map_err(err)?;
            let index = match method {
                None => c
                    .results
                    .iter()
                    .position(|r| kind(&r.method).as_deref() == Some("optimised2y") && r.allocation.is_some())
                    .or(c.recommended)
                    .ok_or_else(|| err("no method could allocate this scope"))?,
                Some(m) => {
                    let want = m.to_lowercase();
                    c.results
                        .iter()
                        .position(|r| kind(&r.method).is_some_and(|k| k == want))
                        .or_else(|| m.parse::<usize>().ok().filter(|i| *i < c.results.len()))
                        .ok_or_else(|| err(format!("unknown method {m}")))?
                }
            };
            let id = osmosis::save_plan(store, &c, index, &o).map_err(err)?;
            Ok(Outcome::ok(
                format!(
                    "Saved plan {id}: {} for {} (lock {}).\nCheck it with `pitwall osmosis apply {id} --dry-run`.",
                    c.results[index].label, c.label, c.next_lock
                ),
                json!({ "plan": id, "method": c.results[index].label }),
            ))
        }
        OsmosisCommand::Plans => {
            let plans = store.osmosis_plans().map_err(err)?;
            let mut s = String::new();
            for p in &plans {
                let scope = p
                    .params
                    .get("scope")
                    .and_then(|v| serde_json::from_value::<ScopeKey>(v.clone()).ok())
                    .map(|k| pw_store::osmosis::osmosis_label(&k))
                    .unwrap_or_default();
                let _ = writeln!(
                    s,
                    "{}  {:<9} {:<26} {}  lock {}",
                    p.id, p.status, scope, p.method, p.lock_date
                );
            }
            if plans.is_empty() {
                s.push_str("No plans. Make one with `pitwall osmosis plan`.");
            }
            Ok(Outcome::ok(s.trim_end(), json!(plans)))
        }
        OsmosisCommand::Apply { plan, dry_run } => {
            let r = osmosis::apply(&ctx.session, store, plan, *dry_run)
                .await
                .map_err(err)?;
            ctx.flush_calls();
            let mut s = String::new();
            if !r.refreshed {
                let _ = writeln!(
                    s,
                    "Could not re-read the scope's points from BRAIN; using the local mirror."
                );
            }
            let held: i64 = r.holding.iter().map(|(_, p)| p).sum();
            let _ = writeln!(
                s,
                "{} alpha(s) in the scope hold {held} points now; each is set to None first.",
                r.holding.len()
            );
            for (id, before, after) in &r.changes {
                let _ = writeln!(s, "{id:<12} {before:>7} → {after:>7}");
            }
            for (id, before) in &r.others_holding {
                let _ = writeln!(s, "{id:<12} {before:>7} → None (outside the plan)");
            }
            let _ = write!(
                s,
                "{} change(s), {} unchanged, {} cleared outside the plan; {} points afterwards.",
                r.changes.len(),
                r.unchanged,
                r.others_holding.len(),
                r.total_after
            );
            if *dry_run {
                let _ = write!(
                    s,
                    "\nDry run: nothing was sent. Apply with `pitwall osmosis apply {plan}`."
                );
            } else {
                let _ = write!(
                    s,
                    "\nCleared {} alpha(s), then set {} on BRAIN.",
                    r.cleared, r.set
                );
                for (id, e) in &r.failed {
                    let _ = write!(s, "\n  {id}: {e}");
                }
            }
            Ok(Outcome::ok(s, json!(r)))
        }
        OsmosisCommand::Clear { scope, dry_run } => {
            let key = held_scope(store, scope)?;
            let r = osmosis::clear_scope(&ctx.session, store, &key, *dry_run)
                .await
                .map_err(err)?;
            ctx.flush_calls();
            let mut s = String::new();
            if !r.refreshed {
                let _ = writeln!(
                    s,
                    "Could not re-read the scope's points from BRAIN; using the local mirror."
                );
            }
            let held: i64 = r.holding.iter().map(|(_, p)| p).sum();
            let _ = writeln!(
                s,
                "{}: {} alpha(s) hold {held} points.",
                pw_store::osmosis::osmosis_label(&key),
                r.holding.len()
            );
            for (id, p) in &r.holding {
                let _ = writeln!(s, "{id:<12} {p:>7} → None");
            }
            if *dry_run {
                let _ = write!(s, "Dry run: nothing was sent. Clear without --dry-run.");
            } else {
                let _ = write!(
                    s,
                    "Cleared {} alpha(s); the scope holds {} points until you apply a plan.",
                    r.cleared, r.total_after
                );
                for (id, e) in &r.failed {
                    let _ = write!(s, "\n  {id}: {e}");
                }
            }
            Ok(Outcome::ok(s, json!(r)))
        }
        OsmosisCommand::Delete { plan } => {
            store.delete_osmosis_plan(plan).map_err(err)?;
            Ok(Outcome::ok(
                format!("Deleted plan {plan}."),
                json!({ "plan": plan }),
            ))
        }
    }
}
