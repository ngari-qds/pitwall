//! `pitwall ladder`, `pitwall fields` and `pitwall powerpool`: the Operator Ladder by hand, the
//! Untapped Fields finder and your record, and the Power Pool picker. Everything reads the local
//! store; only `ladder rung --simulate` sends simulations (through the same queue as the app).

use std::fmt::Write as _;

use pw_auto::ladder::{LadderSpec, OperatorChoice, RungRequest};
use serde_json::json;

use crate::{Env, FieldsCommand, LadderCommand, Outcome, PowerPoolArgs, failure, signed_in};

type Res = Result<Outcome, Outcome>;

fn err(e: impl std::fmt::Display) -> Outcome {
    failure(anyhow::anyhow!("{e}"))
}

// Used only by the Ladder subcommand, which a locked build compiles out.
#[cfg_attr(locked_ladder, allow(dead_code))]
fn choice(s: &str) -> Result<OperatorChoice, Outcome> {
    Ok(match s.to_ascii_lowercase().as_str() {
        "all" | "every" => OperatorChoice::All,
        "best" => OperatorChoice::Best,
        "usual" => OperatorChoice::Usual,
        "unused" => OperatorChoice::Unused,
        other => {
            return Err(err(format!(
                "unknown operator choice {other}: all, best, usual or unused"
            )));
        }
    })
}

#[cfg_attr(locked_ladder, allow(dead_code))]
fn judged_lines(rows: &[pw_auto::ladder::TrialJudged], s: &mut String) {
    for r in rows {
        let _ = writeln!(
            s,
            "{:>3} {:<10} fitness {:>6} · Sharpe {:>6} · {}  {}",
            r.rank.map_or("—".into(), |x| x.to_string()),
            r.state,
            r.fitness.map_or("—".into(), |x| format!("{x:.2}")),
            r.sharpe.map_or("—".into(), |x| format!("{x:.2}")),
            if let Some(u) = &r.unreliable {
                format!("not trusted: {u}")
            } else if r.reversed {
                format!(
                    "negative: ranked as its negation {}",
                    r.signed_expression.as_deref().unwrap_or("")
                )
            } else if r.passes {
                "passes".to_string()
            } else if r.fails.is_empty() {
                "—".to_string()
            } else {
                format!(
                    "fails {}{}",
                    r.fails.join(", "),
                    r.repair.as_deref().map(|x| format!(" ({x})")).unwrap_or_default()
                )
            },
            r.expression.as_deref().unwrap_or(&r.trial_id)
        );
    }
}

#[cfg_attr(locked_ladder, allow(dead_code))]
pub async fn ladder(env: &Env, cmd: &LadderCommand) -> Res {
    let ctx = signed_in(env).await?;
    let store = &ctx.store;
    match cmd {
        LadderCommand::Operators => {
            let st = pw_auto::ladder::standing(store).map_err(err)?;
            let mut s = format!(
                "{} operators the ladder can run. {} audit (alphas submitted since {}: {}): {} used, {} not used yet.\n",
                st.runnable,
                st.audit.quarter,
                st.audit.since,
                st.audit.alphas,
                st.audit.used.len(),
                st.audit.unused.len()
            );
            let _ = writeln!(
                s,
                "Not used yet: {}",
                st.audit
                    .unused
                    .iter()
                    .map(|o| o.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            let _ = writeln!(s, "Your best (average fitness of your alphas using it, n):");
            for b in st.best.iter().take(12) {
                let _ = writeln!(
                    s,
                    "  {:<22} {:.2} ({}{})",
                    b.name,
                    b.fitness,
                    b.alphas,
                    if b.ranked { "" } else { ", too few to rank" }
                );
            }
            let _ = writeln!(
                s,
                "Your usual structure: {} around {}",
                st.primary
                    .iter()
                    .take(3)
                    .map(|u| u.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                st.secondary
                    .iter()
                    .take(3)
                    .map(|u| u.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            Ok(Outcome::ok(s.trim_end(), json!(st)))
        }
        LadderCommand::Judge { trials } => {
            let rows = pw_auto::ladder::judge_trials(store, trials, &LadderSpec::default()).map_err(err)?;
            let mut s = String::new();
            judged_lines(&rows, &mut s);
            Ok(Outcome::ok(s.trim_end(), json!(rows)))
        }
        LadderCommand::Rung {
            fields,
            breed,
            all_at_once,
            keep_fields,
            keep_operators,
            keep_lookbacks,
            sample,
            wrap,
            operators,
            only,
            windows,
            group,
            rung,
            region,
            delay,
            universe,
            hypothesis,
            simulate,
            top,
            crowding_by,
            max_users,
            max_alphas,
            min_value_score,
        } => {
            use pw_auto::race::{self, ManualRequest};
            let by = match crowding_by.to_ascii_lowercase().as_str() {
                "users" => pw_auto::ladder::CrowdingBy::Users,
                "alphas" => pw_auto::ladder::CrowdingBy::Alphas,
                "both" => pw_auto::ladder::CrowdingBy::Both,
                "either" => pw_auto::ladder::CrowdingBy::Either,
                other => {
                    return Err(failure(anyhow::anyhow!(
                        "--crowding-by takes users, alphas, both or either, not {other}"
                    )));
                }
            };
            let settings = race::settings_for(
                store,
                Some("EQUITY"),
                Some(region),
                Some(*delay),
                Some(universe),
                &serde_json::Map::new(),
            )
            .map_err(err)?;
            let spec = LadderSpec {
                operators: choice(operators)?,
                only: only.clone(),
                windows: windows.clone(),
                group: group.clone(),
                top_k: (*top).max(1) as u32,
                field_rule: pw_auto::ladder::FieldRule {
                    by,
                    max_users: (*max_users).max(0),
                    max_alphas: (*max_alphas).max(0),
                    min_value_score: *min_value_score,
                },
                ..LadderSpec::default()
            };
            let req = RungRequest {
                settings: settings.clone(),
                fields: fields
                    .iter()
                    .flat_map(|f| f.split([',', ' ']))
                    .filter(|f| !f.is_empty())
                    .map(str::to_string)
                    .collect(),
                wrap: wrap.clone(),
                spec,
                rung: *rung,
                engineer: breed.as_ref().map(|e| pw_auto::ladder::Engineer {
                    expression: e.clone(),
                    fields: !*keep_fields,
                    operators: !*keep_operators,
                    lookbacks: !*keep_lookbacks,
                    mode: if *all_at_once {
                        pw_auto::genetic::Mode::All
                    } else {
                        pw_auto::genetic::Mode::One
                    },
                    sample: *sample,
                    ..pw_auto::ladder::Engineer::default()
                }),
            };
            let r = pw_auto::ladder::manual_rung(store, &req).map_err(err)?;
            let mut s = format!(
                "Rung {}: {} expression(s), {} left out\n",
                r.rung,
                r.items.len(),
                r.skipped.len()
            );
            for n in &r.notes {
                let _ = writeln!(s, "note: {n}");
            }
            for i in &r.items {
                let _ = writeln!(s, "  {}", i.expression);
            }
            for k in r.skipped.iter().take(40) {
                let _ = writeln!(s, "  left out: {} on {}: {}", k.operator, k.input, k.reason);
            }
            if !*simulate || r.items.is_empty() {
                if !r.items.is_empty() {
                    s.push_str("Add --simulate to queue, simulate and judge it.\n");
                }
                return Ok(Outcome::ok(s.trim_end(), json!(r)));
            }
            let catalog = pw_auto::catalog::compiler_catalog(store)
                .map_err(err)?
                .unwrap_or_default();
            let requests: Vec<ManualRequest> = r
                .items
                .iter()
                .map(|i| ManualRequest {
                    expression: i.expression.clone(),
                    settings: settings.clone(),
                    label: Some(format!("ladder rung {}: {}", r.rung, i.operator)),
                    hypothesis_id: hypothesis.clone(),
                    kind: Default::default(),
                    selection: None,
                    combo: None,
                })
                .collect();
            let queued = race::queue_manual(store, &catalog, &requests, false).map_err(err)?;
            let ids: Vec<String> = queued.iter().filter_map(|q| q.trial_id.clone()).collect();
            for q in queued.iter().filter(|q| q.error.is_some()) {
                let _ = writeln!(s, "not sent: {}", q.error.as_deref().unwrap_or_default());
            }
            env.prompt.progress(&format!(
                "Simulating rung {} ({} simulations)…",
                r.rung,
                ids.len()
            ));
            for _ in 0..36_000 {
                match pw_auto::driver::step(&ctx.session, store, &ctx.governor).await {
                    Ok(x) if x.held.is_some() => {
                        let _ = writeln!(s, "held: {}", x.held.unwrap_or_default());
                        break;
                    }
                    Ok(_) => {}
                    Err(e) => return Err(err(e)),
                }
                let done = ids.iter().all(|id| {
                    store
                        .trial(id)
                        .is_ok_and(|t| matches!(t.state.as_str(), "done" | "failed" | "cancelled"))
                });
                if done {
                    break;
                }
                tokio::time::sleep(pw_auto::driver::next_wait(store).min(std::time::Duration::from_secs(2)))
                    .await;
            }
            let rows = pw_auto::ladder::judge_trials(store, &ids, &req.spec).map_err(err)?;
            judged_lines(&rows, &mut s);
            let best: Vec<&str> = rows
                .iter()
                .filter(|x| x.rank.is_some())
                .take((*top).max(1))
                .map(|x| x.trial_id.as_str())
                .collect();
            if let Some(hit) = rows.iter().find(|x| x.meets_target) {
                if hit.reversed {
                    let _ = writeln!(
                        s,
                        "Target reached negated: simulate {} (pitwall simulate), the alpha that passes",
                        hit.signed_expression.as_deref().unwrap_or(&hit.trial_id)
                    );
                } else {
                    let _ = writeln!(
                        s,
                        "Target reached: {} (alpha {}): try it in other settings (pitwall simulate … --set neutralization=SECTOR, or --universe), then pitwall submit",
                        hit.expression.as_deref().unwrap_or(&hit.trial_id),
                        hit.alpha_id.as_deref().unwrap_or("?")
                    );
                }
            }
            // Reaching the target ends nothing: the best can be wrapped and tested further.
            if !best.is_empty() {
                let _ = writeln!(
                    s,
                    "Next rung: pitwall ladder rung --rung {} --region {region} --delay {delay} --universe {universe}{} --simulate",
                    r.rung + 1,
                    best.iter().map(|b| format!(" --wrap {b}")).collect::<String>()
                );
            }
            Ok(Outcome::ok(s.trim_end(), json!({ "rung": r, "judged": rows })))
        }
    }
}

pub async fn fields(env: &Env, cmd: &FieldsCommand) -> Res {
    let ctx = signed_in(env).await?;
    let store = &ctx.store;
    match cmd {
        FieldsCommand::Untapped {
            region,
            delay,
            universe,
            max_users,
            virgin,
            min_coverage,
            min_history,
            min_value_score,
            matrix_only,
            count,
            no_spread,
        } => {
            let req = pw_auto::untapped::FinderRequest {
                region: region.to_ascii_uppercase(),
                delay: *delay,
                universe: universe.to_ascii_uppercase(),
                max_users: Some(*max_users),
                virgin_only: *virgin,
                min_coverage: *min_coverage,
                min_history: *min_history,
                min_value_score: *min_value_score,
                kinds: if *matrix_only {
                    vec!["MATRIX".into()]
                } else {
                    vec!["MATRIX".into(), "VECTOR".into()]
                },
                count: *count,
                stratify: !*no_spread,
                ..pw_auto::untapped::FinderRequest::default()
            };
            let f = pw_auto::untapped::find(store, &req).map_err(err)?;
            let mut s = format!(
                "{} of {} eligible, from {} fields in {}{}\n",
                f.fields.len(),
                f.eligible,
                f.considered,
                f.scope,
                if f.record_alphas > 0 {
                    format!(" · ranked by your record ({} alphas)", f.record_alphas)
                } else {
                    String::new()
                }
            );
            for x in &f.fields {
                let _ = writeln!(
                    s,
                    "{:>5.2}  {:<34} users {:>3} · coverage {:>3} · history {:>3} · value {:>4} · {} ({}){}",
                    x.expected,
                    x.id,
                    x.users.map_or("—".into(), |u| u.to_string()),
                    x.coverage.map_or("—".into(), |c| format!("{:.0}%", c * 100.0)),
                    x.history.map_or("—".into(), |c| format!("{:.0}%", c * 100.0)),
                    x.value_score.map_or("—".into(), |v| format!("{v:.1}")),
                    x.dataset_id.as_deref().unwrap_or("—"),
                    x.category.as_deref().unwrap_or("—"),
                    if x.regions.is_empty() {
                        String::new()
                    } else {
                        format!(" · also in {}", x.regions.join(", "))
                    }
                );
            }
            for (why, n) in &f.left_out {
                let _ = writeln!(s, "left out {n}: {why}");
            }
            for n in &f.notes {
                let _ = writeln!(s, "note: {n}");
            }
            if !f.fields.is_empty() {
                let _ = writeln!(
                    s,
                    "Ladder them: pitwall ladder rung --region {region} --delay {delay} --universe {universe}{} --simulate",
                    f.fields
                        .iter()
                        .take(3)
                        .map(|x| format!(" --field {}", x.id))
                        .collect::<String>()
                );
            }
            Ok(Outcome::ok(s.trim_end(), json!(f)))
        }
        FieldsCommand::Kind { target, kind } => {
            if let Some(t) = target {
                let target = if t.starts_with("dataset:") || t.starts_with("field:") {
                    t.clone()
                } else {
                    format!("field:{t}")
                };
                let k = match kind.as_deref().map(str::to_ascii_lowercase).as_deref() {
                    Some("matrix") => Some("MATRIX"),
                    Some("vector") => Some("VECTOR"),
                    Some("listed") | Some("brain") => None,
                    other => {
                        return Err(err(format!(
                            "say matrix, vector or listed (not {})",
                            other.unwrap_or("nothing")
                        )));
                    }
                };
                store.set_kind_correction(&target, k, "you", None).map_err(err)?;
            }
            let all = store.kind_corrections().map_err(err)?;
            let mut s = String::new();
            if all.is_empty() {
                s.push_str("No field or dataset is treated as another type than the listings say.\n");
            }
            for c in &all {
                let _ = writeln!(
                    s,
                    "{} · {} ({}{})",
                    c.target,
                    c.kind.to_ascii_lowercase(),
                    if c.source == "learned" { "learned" } else { "yours" },
                    c.reason.as_deref().map(|r| format!(": {r}")).unwrap_or_default()
                );
            }
            Ok(Outcome::ok(s, serde_json::to_value(&all).unwrap_or_default()))
        }
        FieldsCommand::Record { region, all } => {
            let r = pw_auto::record::record(
                store,
                &pw_auto::record::RecordRequest {
                    region: region.as_ref().map(|x| x.to_ascii_uppercase()),
                    submitted_only: !*all,
                    ..pw_auto::record::RecordRequest::default()
                },
            )
            .map_err(err)?;
            let mut s = String::new();
            for m in &r.markets {
                let _ = writeln!(
                    s,
                    "{} · {} alpha(s), {} with an out-of-sample Sharpe · average fitness {:.2}",
                    m.market, m.alphas, m.with_os, m.prior
                );
                for (label, rows) in [
                    ("neutralization", &m.neutralization),
                    ("decay", &m.decay),
                    ("datasets", &m.datasets),
                    ("categories", &m.categories),
                    ("outer operator", &m.outer_operators),
                    ("researchers on its fields", &m.crowding),
                    ("coverage of its fields", &m.coverage),
                    ("data fields", &m.field_count),
                ] {
                    let best: Vec<String> = rows
                        .iter()
                        .take(4)
                        .map(|x| {
                            format!(
                                "{} {:.2} (n {}{})",
                                x.value,
                                x.score,
                                x.n,
                                x.os_sharpe.map(|o| format!(", OS {o:.2}")).unwrap_or_default()
                            )
                        })
                        .collect();
                    if !best.is_empty() {
                        let _ = writeln!(s, "  {label}: {}", best.join(" · "));
                    }
                }
            }
            for n in &r.notes {
                let _ = writeln!(s, "note: {n}");
            }
            Ok(Outcome::ok(s.trim_end(), json!(r)))
        }
    }
}

pub async fn powerpool(env: &Env, a: &PowerPoolArgs) -> Res {
    let ctx = signed_in(env).await?;
    let marks = pw_auto::powerpool::Marks {
        region: a.region.clone().unwrap_or_default().to_ascii_uppercase(),
        delay: a.delay,
        max_turnover: a.max_turnover,
        min_returns: a.min_returns,
        max_drawdown: a.max_drawdown,
        min_sharpe: a.min_sharpe,
        min_fitness: a.min_fitness,
        max_prod_correlation: a.max_prod_correlation,
        max_pairwise: a.max_pairwise,
        single_field: a.single_field,
        include_submitted: !a.unsubmitted_only,
        count: a.count,
        ..pw_auto::powerpool::Marks::default()
    };
    let p = pw_auto::powerpool::pick(&ctx.store, &marks).map_err(err)?;
    let mut s = format!(
        "{} picked · {} too correlated · {} missed a mark\n",
        p.picked.len(),
        p.correlated.len(),
        p.missed.len()
    );
    for c in &p.picked {
        let _ = writeln!(
            s,
            "  {:<12} Sharpe {:.2} · fitness {:.2} · turnover {:.1}% · returns {:.1}% · drawdown {:.1}%{}  {}",
            c.alpha_id,
            c.sharpe.unwrap_or(0.0),
            c.fitness.unwrap_or(0.0),
            c.turnover.unwrap_or(0.0) * 100.0,
            c.returns.unwrap_or(0.0) * 100.0,
            c.drawdown.unwrap_or(0.0).abs() * 100.0,
            c.max_correlation
                .map(|m| format!(" · max corr {m:.2}"))
                .unwrap_or_default(),
            c.code.as_deref().unwrap_or("")
        );
    }
    for n in &p.notes {
        let _ = writeln!(s, "note: {n}");
    }
    Ok(Outcome::ok(s.trim_end(), json!(p)))
}
