//! `pitwall pool …`: the pool map, pyramids and Genius, and the combo lab, as on the Portfolio
//! screen.

use std::fmt::Write as _;

use pw_auto::strategy::{self, ComboRequest, PoolMapOptions};
use serde_json::json;

use crate::{Env, Outcome, PoolCommand, failure, signed_in};

type Res = Result<Outcome, Outcome>;

fn err(e: impl std::fmt::Display) -> Outcome {
    failure(anyhow::anyhow!("{e}"))
}

fn num(x: Option<f64>) -> String {
    x.map_or_else(|| "—".into(), |v| format!("{v:.2}"))
}

/// An average shown as it is, not rounded, with what it is made of (`13 / 3 = 4.333333333333333`).
fn as_is(avg: Option<f64>, sum: Option<f64>, over: u32) -> String {
    match (avg, sum) {
        (Some(a), Some(s)) => format!("{s} / {over} = {a}"),
        _ => "—".into(),
    }
}

pub async fn run(env: &Env, c: &PoolCommand) -> Res {
    let ctx = signed_in(env).await?;
    match c {
        PoolCommand::Map {
            region,
            delay,
            threshold,
            limit,
            all,
        } => {
            let map = strategy::pool_map(
                &ctx.store,
                &PoolMapOptions {
                    region: region.clone(),
                    delay: *delay,
                    threshold: Some(*threshold),
                    limit: Some(*limit),
                    include_unsubmitted: *all,
                },
            )
            .map_err(err)?;
            let mut s = format!(
                "{} alpha(s) mapped · mean |ρ| {} · {:.0}% in crowded clusters{}{}\n",
                map.alphas.len(),
                num(map.mean_abs_correlation),
                map.crowded_share * 100.0,
                if map.without_pnl.is_empty() {
                    String::new()
                } else {
                    format!(" · {} without daily PnL", map.without_pnl.len())
                },
                if map.left_out > 0 {
                    format!(" · {} beyond the limit", map.left_out)
                } else {
                    String::new()
                },
            );
            for (i, cl) in map
                .clusters
                .iter()
                .enumerate()
                .filter(|(_, c)| c.members.len() > 1)
            {
                let cats: Vec<String> = cl.categories.iter().map(|(c, n)| format!("{c} {n}")).collect();
                let _ = writeln!(
                    s,
                    "{}cluster {} · {} alphas · mean ρ {:.2} · {} · {}",
                    if cl.crowded { "! " } else { "  " },
                    i + 1,
                    cl.members.len(),
                    cl.mean_correlation,
                    cats.join(", "),
                    cl.members.join(" ")
                );
            }
            Ok(Outcome::ok(s.trim_end(), json!(map)))
        }
        PoolCommand::Control { alpha } => {
            let w = pw_auto::spc::watch(&ctx.store, alpha.as_deref()).map_err(err)?;
            let label = |s: pw_auto::spc::ControlStatus| match s {
                pw_auto::spc::ControlStatus::OutOfControl => "OUT OF CONTROL",
                pw_auto::spc::ControlStatus::Watch => "watch",
                pw_auto::spc::ControlStatus::InControl => "in control",
                pw_auto::spc::ControlStatus::TooNew => "too new",
                pw_auto::spc::ControlStatus::NoBaseline => "no baseline",
            };
            let mut s = String::new();
            for a in &w.alphas {
                let c = &a.chart;
                s.push_str(&format!(
                    "{:<10} {:<15} {} D{} · IS Sharpe {} → OS {} · {} week(s) out of sample\n",
                    a.alpha_id,
                    label(c.status),
                    a.region.as_deref().unwrap_or("?"),
                    a.delay.unwrap_or(0),
                    num(c.is_sharpe),
                    num(c.os_sharpe),
                    c.os_weeks
                ));
                for sig in c.signals.iter().filter(|x| x.current || alpha.is_some()) {
                    s.push_str(&format!(
                        "    {} {}: {}\n",
                        pw_store::series::date_string(sig.week),
                        sig.rule,
                        sig.message
                    ));
                }
            }
            if w.alphas.is_empty() {
                s.push_str("No live alpha with daily PnL: fetch it with `pitwall sync pnl`.\n");
            }
            if !w.without_pnl.is_empty() {
                s.push_str(&format!(
                    "{} live alpha(s) without daily PnL yet.\n",
                    w.without_pnl.len()
                ));
            }
            Ok(Outcome::ok(s.trim_end(), json!(w)))
        }
        PoolCommand::Coverage { days } => {
            let m = pw_auto::coverage::coverage_map(&ctx.store, *days).map_err(err)?;
            let mut s = format!(
                "{} · last {} day(s): {} simulation(s), {} placed in a pyramid\n",
                m.quarter, m.days, m.simulations, m.placed
            );
            let mut gaps: Vec<&pw_auto::coverage::CoverageCell> =
                m.cells.iter().filter(|c| c.state == "gap").collect();
            gaps.sort_by(|a, b| {
                b.multiplier
                    .unwrap_or(1.0)
                    .total_cmp(&a.multiplier.unwrap_or(1.0))
                    .then(a.simulated.cmp(&b.simulated))
            });
            for (region, delay) in &m.rows {
                let cells: Vec<String> = m
                    .cells
                    .iter()
                    .filter(|c| {
                        &c.region == region
                            && c.delay == *delay
                            && (c.simulated > 0 || c.live > 0 || c.this_quarter > 0)
                    })
                    .map(|c| format!("{} {}/{} sims, {} live", c.category, c.good, c.simulated, c.live))
                    .collect();
                if !cells.is_empty() {
                    let _ = writeln!(s, "{region} D{delay}: {}", cells.join(" · "));
                }
            }
            if !gaps.is_empty() {
                let _ = writeln!(
                    s,
                    "Gaps (open to you, little research, nothing this quarter): {}",
                    gaps.iter()
                        .take(12)
                        .map(|c| format!("{} D{} {}", c.region, c.delay, c.category))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            Ok(Outcome::ok(s.trim_end(), json!(m)))
        }
        PoolCommand::Genius { days } => {
            let rows = strategy::genius_history(&ctx.store, *days).map_err(err)?;
            let mut s = String::new();
            for r in &rows {
                let n = |k: &str| {
                    r.stats
                        .get(k)
                        .and_then(serde_json::Value::as_f64)
                        .map_or("—".to_string(), |v| format!("{v}"))
                };
                let moved: Vec<String> = r.change.iter().map(|(k, v)| format!("{k} {v:+}")).collect();
                let _ = writeln!(
                    s,
                    "{}  signals {} · pyramids {} · distinct operators {} · streak {}{}",
                    r.day,
                    n("signals"),
                    n("pyramids"),
                    n("totalOperators"),
                    n("streak"),
                    if moved.is_empty() {
                        String::new()
                    } else {
                        format!("  ({})", moved.join(", "))
                    }
                );
            }
            if rows.is_empty() {
                s.push_str("No snapshots yet: one is kept each day `pitwall pool pyramids` (or the app's Pyramids tab) is read.");
            }
            Ok(Outcome::ok(s.trim_end(), json!(rows)))
        }
        PoolCommand::Pyramids => {
            let o = strategy::overview(&ctx.store).map_err(err)?;
            let g = &o.genius;
            let mut s = format!(
                "{} · {} signal(s) · {} pyramid(s) touched · {} with {}+ this quarter · {} started · streak {}\n\
                 operators per alpha {} · fields per alpha {} (lower is better) · {} operators, {} fields in all\n\
                 {}\n",
                g.quarter,
                g.signals,
                g.pyramids,
                o.complete,
                o.threshold,
                o.started,
                match g.streak {
                    Some(n) => format!("{}{n} day(s)", if g.streak_at_least { "at least " } else { "" }),
                    None => "not fetched".into(),
                },
                as_is(g.avg_operators, g.operators_sum, g.operators_over),
                as_is(g.avg_fields, g.fields_sum, g.counted),
                g.total_operators,
                g.total_fields,
                if o.grid.source == "brain" {
                    "Pyramid counts are BRAIN's own.".to_string()
                } else {
                    "Pyramid counts come from your fetched alphas; `pitwall sync account` fetches BRAIN's own.".to_string()
                },
            );
            for (region, delay) in &o.grid.rows {
                let cells: Vec<String> = o
                    .grid
                    .cells
                    .iter()
                    .filter(|c| {
                        &c.region == region && c.delay == *delay && (c.live > 0 || c.this_quarter > 0)
                    })
                    .map(|c| format!("{} {}/{}", c.category, c.this_quarter, o.threshold))
                    .collect();
                let _ = writeln!(
                    s,
                    "  {region}·D{delay}: {}",
                    if cells.is_empty() {
                        "—".into()
                    } else {
                        cells.join(", ")
                    }
                );
            }
            if !o.gaps.is_empty() {
                let gaps: Vec<String> = o
                    .gaps
                    .iter()
                    .take(12)
                    .map(|g| format!("{}·D{} {}", g.region, g.delay, g.category))
                    .collect();
                let _ = write!(s, "Untouched: {}", gaps.join(", "));
            }
            Ok(Outcome::ok(s.trim_end(), json!(o)))
        }
        PoolCommand::Combo {
            region,
            delay,
            category,
            alphas,
            top,
            window,
            os_only,
        } => {
            let lab = strategy::combo_lab(
                &ctx.store,
                &ComboRequest {
                    region: region.clone(),
                    delay: *delay,
                    category: category.clone(),
                    alpha_ids: alphas.clone(),
                    top: Some(*top),
                    window: Some(*window),
                    os_only: *os_only,
                },
            )
            .map_err(err)?;
            if lab.combos.is_empty() {
                return Err(err(format!(
                    "{} alpha(s) with daily PnL here; the lab needs two or more with 20 days in common{}",
                    lab.members.len(),
                    if lab.missing_pnl.is_empty() {
                        String::new()
                    } else {
                        format!(" ({} need PnL synced)", lab.missing_pnl.len())
                    }
                )));
            }
            let mut s = format!(
                "{} alpha(s) · last {} days{}\n",
                lab.members.len(),
                lab.window,
                if lab.os_only {
                    " · each from its OS start"
                } else {
                    ""
                }
            );
            for c in &lab.combos {
                let mut w = c.weights.clone();
                w.sort_by(|a, b| b.1.total_cmp(&a.1));
                let top: Vec<String> = w
                    .iter()
                    .take(4)
                    .map(|(id, x)| format!("{id} {:.0}%", x * 100.0))
                    .collect();
                let _ = writeln!(
                    s,
                    "  {:<26} Sharpe {:>5.2} · drawdown {:>4.1}% · best single {:.2} · {}",
                    c.label,
                    c.sharpe,
                    c.drawdown * 100.0,
                    c.best_single,
                    top.join(", ")
                );
            }
            Ok(Outcome::ok(s.trim_end(), json!(lab)))
        }
    }
}
