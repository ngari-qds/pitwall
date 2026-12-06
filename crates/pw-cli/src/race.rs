//! `pitwall simulate`, `pitwall queue` and `pitwall submit`: Race Control from the command line,
//! the same as the desktop app's Workbench and Queue.

use std::fmt::Write as _;
use std::time::Duration;

use pw_auto::driver;
use pw_auto::race::{self, ManualRequest, RaceError, SubmitOutcome};
use serde_json::{Map, Value, json};

use crate::{Ctx, Env, Outcome, SimulateArgs, failure, read_input, signed_in, signed_out};

type Res = Result<Outcome, Outcome>;

pub(crate) fn race_failure(e: RaceError) -> Outcome {
    match e {
        RaceError::Session(pw_session::SessionError::Locked(state)) => signed_out(&state),
        e => failure(anyhow::anyhow!("{e}")),
    }
}

pub(crate) fn catalog(ctx: &Ctx) -> Box<dyn pw_fx::Catalog + Send + Sync> {
    match pw_auto::catalog::compiler_catalog(&ctx.store) {
        Ok(Some(c)) => Box::new(c),
        _ => Box::new(pw_fx::NoCatalog),
    }
}

/// `name=value` settings: numbers and booleans as such, everything else as text.
pub(crate) fn overrides(set: &[String]) -> Result<Map<String, Value>, Outcome> {
    let mut out = Map::new();
    for kv in set {
        let (k, v) = kv
            .split_once('=')
            .ok_or_else(|| failure(anyhow::anyhow!("--set takes name=value, not {kv}")))?;
        let value = if let Ok(n) = v.parse::<i64>() {
            json!(n)
        } else if let Ok(x) = v.parse::<f64>() {
            json!(x)
        } else if let Ok(b) = v.parse::<bool>() {
            json!(b)
        } else {
            json!(v.to_ascii_uppercase())
        };
        out.insert(k.trim().to_string(), value);
    }
    Ok(out)
}

/// Plateau variants: each window on the canonical grid moved to its neighbours (up to six).
fn variants(expression: &str) -> Vec<String> {
    let grid = pw_auto::archetypes::CANONICAL_WINDOWS;
    let mut out = Vec::new();
    for (from, to) in pw_auto::crew::window_literals(expression)
        .into_iter()
        .flat_map(|w| {
            let i = grid.iter().position(|g| *g == w);
            [i.and_then(|i| i.checked_sub(1)), i.map(|i| i + 1)]
                .into_iter()
                .flatten()
                .filter_map(move |j| grid.get(j).map(|n| (w, *n)))
        })
    {
        let v = pw_auto::crew::replace_window(expression, from, to);
        if v != expression && !out.contains(&v) && out.len() < 6 {
            out.push(v);
        }
    }
    out
}

pub async fn simulate(env: &Env, a: &SimulateArgs) -> Res {
    let ctx = signed_in(env).await?;
    let kind = if a.selection.is_some() {
        pw_brain::SimulationKind::Super
    } else {
        pw_brain::SimulationKind::Regular
    };
    let expression = match kind {
        pw_brain::SimulationKind::Super => String::new(),
        pw_brain::SimulationKind::Regular => read_input(env, a.file.as_ref())
            .map_err(failure)?
            .trim()
            .to_string(),
    };
    let settings = race::settings_for_kind(
        &ctx.store,
        kind,
        a.scope.instrument.as_deref(),
        a.scope.region.as_deref(),
        a.scope.delay,
        a.scope.universe.as_deref(),
        &overrides(&a.set)?,
    )
    .map_err(race_failure)?;
    let cat = catalog(&ctx);
    let mut requests = vec![ManualRequest {
        expression: expression.clone(),
        settings: settings.clone(),
        label: a.label.clone(),
        hypothesis_id: a.hypothesis.clone(),
        kind,
        selection: a.selection.clone(),
        combo: a.combo.clone(),
    }];
    if a.variants && kind == pw_brain::SimulationKind::Regular {
        for (i, v) in variants(&expression).into_iter().enumerate() {
            requests.push(ManualRequest {
                expression: v,
                settings: settings.clone(),
                label: a.label.as_ref().map(|l| format!("{l} · variant {}", i + 1)),
                hypothesis_id: a.hypothesis.clone(),
                kind: Default::default(),
                selection: None,
                combo: None,
            });
        }
    }
    let pf = race::preflight(&ctx.store, cat.as_ref(), &requests[0]).map_err(race_failure)?;
    let mut human = format!(
        "{}{} · {}·D{}·{} · {} · decay {} · {}\n",
        if kind == pw_brain::SimulationKind::Super {
            "SuperAlpha · "
        } else {
            ""
        },
        if pf.simulatable {
            "compiles"
        } else {
            "does not compile"
        },
        settings.region,
        settings.delay,
        settings.universe,
        settings.neutralization,
        settings.decay,
        match pf.cost {
            0 => "costs nothing".to_string(),
            n => format!("costs {n} simulation"),
        }
    );
    for part in pf.parts.iter().filter(|p| !p.simulatable) {
        let _ = writeln!(
            human,
            "{}: {}",
            part.part,
            part.first_error.as_deref().unwrap_or("does not compile")
        );
    }
    for p in &pf.settings_problems {
        let _ = writeln!(human, "settings: {p}");
    }
    if let Some(d) = &pf.duplicate {
        let _ = writeln!(
            human,
            "already simulated: {}",
            serde_json::to_string(d).unwrap_or_default()
        );
    }
    if pf.family_trials > 0 {
        let _ = writeln!(
            human,
            "{} earlier tries in this expression family",
            pf.family_trials
        );
    }
    if a.dry_run || !pf.simulatable || !pf.settings_problems.is_empty() {
        let ok = pf.simulatable && pf.settings_problems.is_empty();
        let out = Outcome::ok(human.trim_end(), json!({ "preflight": pf, "settings": settings }));
        return if ok || a.dry_run {
            Ok(out)
        } else {
            Err(failure(anyhow::anyhow!("{}", human.trim_end())))
        };
    }
    let queued = race::queue_manual(&ctx.store, cat.as_ref(), &requests, a.again).map_err(race_failure)?;
    let trial_ids: Vec<String> = queued.iter().filter_map(|q| q.trial_id.clone()).collect();
    for q in &queued {
        match (&q.trial_id, &q.reused, &q.error) {
            (Some(t), _, _) => {
                let _ = writeln!(human, "queued {t}: {}", q.expression);
            }
            (_, Some(d), _) => {
                let _ = writeln!(
                    human,
                    "reused {}: {}",
                    serde_json::to_string(d).unwrap_or_default(),
                    q.expression
                );
            }
            (_, _, Some(e)) => {
                let _ = writeln!(human, "not sent ({e}): {}", q.expression);
            }
            _ => {}
        }
    }
    if a.wait && !trial_ids.is_empty() {
        env.prompt.progress("Simulating…");
        for _ in 0..3_600 {
            match driver::step(&ctx.session, &ctx.store, &ctx.governor).await {
                Ok(r) if r.held.is_some() => {
                    let _ = writeln!(human, "held: {}", r.held.unwrap_or_default());
                    break;
                }
                Ok(_) => {}
                Err(driver::DriverError::Session(pw_session::SessionError::Locked(state))) => {
                    return Err(signed_out(&state));
                }
                Err(e) => return Err(failure(anyhow::anyhow!("{e}"))),
            }
            let trials = ctx.store.manual_trials(200).map_err(|e| failure(e.into()))?;
            let mine: Vec<_> = trials.iter().filter(|t| trial_ids.contains(&t.id)).collect();
            if mine
                .iter()
                .all(|t| t.state == "done" || t.state == "failed" || t.state == "cancelled")
            {
                for t in mine {
                    let _ = writeln!(
                        human,
                        "{} {}: Sharpe {} · fitness {} · turnover {}{}",
                        t.state,
                        t.alpha_id.as_deref().unwrap_or(&t.id),
                        t.sharpe.map_or("—".into(), |x| format!("{x:.2}")),
                        t.fitness.map_or("—".into(), |x| format!("{x:.2}")),
                        t.turnover.map_or("—".into(), |x| format!("{:.1}%", x * 100.0)),
                        t.error
                            .as_ref()
                            .and_then(|e| e.get("message"))
                            .and_then(Value::as_str)
                            .map(|m| format!(" · {m}"))
                            .unwrap_or_default()
                    );
                }
                break;
            }
            tokio::time::sleep(driver::next_wait(&ctx.store).min(Duration::from_secs(2))).await;
        }
    } else if !trial_ids.is_empty() {
        human.push_str("Queued: the desktop app runs it, or add --wait; `pitwall queue` shows it.");
    }
    ctx.flush_calls();
    let trials: Vec<_> = ctx
        .store
        .manual_trials(200)
        .map_err(|e| failure(e.into()))?
        .into_iter()
        .filter(|t| trial_ids.contains(&t.id))
        .collect();
    Ok(Outcome::ok(
        human.trim_end(),
        json!({ "preflight": pf, "queued": queued, "trials": trials }),
    ))
}

/// Concurrency settings to change from the command line (unset ones are kept).
#[derive(Debug, Clone, Copy, Default)]
pub struct ConcurrencyChange {
    pub limit: Option<u32>,
    pub super_limit: Option<u32>,
    pub agnostic_limit: Option<u32>,
    pub lanes: Option<u32>,
    pub agents_tune: Option<bool>,
    pub batch_size: Option<u32>,
    pub notice_sharpe: Option<f64>,
}

pub async fn queue(
    env: &Env,
    cancel: Option<&str>,
    limit: u32,
    change: ConcurrencyChange,
    retry: bool,
) -> Res {
    let ctx = signed_in(env).await?;
    if let Some(job) = cancel {
        ctx.store.cancel_job(job).map_err(|e| failure(e.into()))?;
        return Ok(Outcome::ok(
            format!("Cancelled {job} before it reached BRAIN."),
            json!({ "cancelled": job }),
        ));
    }
    let mut head = String::new();
    if change.limit.is_some()
        || change.super_limit.is_some()
        || change.agnostic_limit.is_some()
        || change.lanes.is_some()
        || change.agents_tune.is_some()
        || change.batch_size.is_some()
        || change.notice_sharpe.is_some()
    {
        let c = ctx.store.concurrency().map_err(|e| failure(e.into()))?;
        let limit = change.limit.unwrap_or(c.limit);
        ctx.store
            .set_concurrency(&pw_store::queue::ConcurrencySettings {
                limit,
                super_limit: change.super_limit.unwrap_or(c.super_limit).min(limit),
                agnostic_limit: change.agnostic_limit.unwrap_or(c.agnostic_limit).min(limit),
                lanes: change.lanes.unwrap_or(c.lanes),
                agents_tune: change.agents_tune.unwrap_or(c.agents_tune),
                batch_size: change.batch_size,
                notice_sharpe: change.notice_sharpe,
            })
            .map_err(|e| failure(e.into()))?;
    }
    if retry {
        let r = ctx.store.retry_failed_jobs(&[]).map_err(|e| failure(e.into()))?;
        let _ = writeln!(
            head,
            "retrying {} failed job(s): {} result(s) read again at no cost, {} simulation(s) sent again",
            r.jobs, r.reread, r.resent
        );
    }
    let (summary, data) = summary(&ctx, limit)?;
    Ok(Outcome::ok(format!("{head}{summary}").trim_end(), data))
}

/// Cancels every simulation not yet sent, from one source or from all but campaigns.
pub async fn queue_cancel_all(env: &Env, source: Option<&str>) -> Res {
    const SOURCES: [&str; 6] = [
        "workbench",
        "invent",
        "templates",
        "superalpha",
        "campaign",
        "checks",
    ];
    if let Some(s) = source
        && !SOURCES.contains(&s)
    {
        return Err(failure(anyhow::anyhow!(
            "unknown source {s}; one of {}",
            SOURCES.join(", ")
        )));
    }
    let ctx = signed_in(env).await?;
    let n = ctx
        .store
        .cancel_queued(source, &[])
        .map_err(|e| failure(e.into()))?;
    Ok(Outcome::ok(
        format!(
            "Cancelled {n} simulation(s) before they reached BRAIN{}; nothing was spent.",
            source.map(|s| format!(" (from {s})")).unwrap_or_default()
        ),
        json!({ "cancelled": n, "source": source }),
    ))
}

/// The queue as `pitwall queue` shows it: concurrency, counts, and the latest simulations.
fn summary(ctx: &Ctx, limit: u32) -> Result<(String, Value), Outcome> {
    let c = ctx.store.concurrency().map_err(|e| failure(e.into()))?;
    let mut s = String::new();
    let _ = writeln!(
        s,
        "with BRAIN {} of {} at once{} (SuperAlphas {} of {}, region-agnostic {} of {}) · {}",
        c.in_flight,
        c.effective,
        if c.effective < c.limit {
            format!(
                " (your setting {}; BRAIN's slots were full, so fewer for a while)",
                c.limit
            )
        } else {
            String::new()
        },
        c.super_in_flight,
        c.super_limit,
        c.agnostic_in_flight,
        c.agnostic_limit,
        if c.lanes == 1 {
            "campaigns take turns".to_string()
        } else {
            format!("{} campaigns at once", c.lanes)
        }
    );
    let counts = ctx.store.queue_counts().map_err(|e| failure(e.into()))?;
    let jobs = ctx.store.jobs(&[], limit).map_err(|e| failure(e.into()))?;
    let trials = ctx.store.manual_trials(limit).map_err(|e| failure(e.into()))?;
    let _ = writeln!(
        s,
        "queued {} · with BRAIN {} · done {} · failed {} · cancelled {}",
        counts.queued,
        counts.sent + counts.sending,
        counts.done,
        counts.failed,
        counts.cancelled
    );
    for t in &trials {
        let _ = writeln!(
            s,
            "{} {:<9} {}·D{}·{} {}{}",
            t.alpha_id.as_deref().unwrap_or(&t.id),
            t.state,
            t.settings.get("region").and_then(Value::as_str).unwrap_or("?"),
            t.settings.get("delay").and_then(Value::as_u64).unwrap_or(0),
            t.settings.get("universe").and_then(Value::as_str).unwrap_or("?"),
            t.expression,
            t.sharpe.map(|x| format!("  Sharpe {x:.2}")).unwrap_or_default()
        );
    }
    let busy = counts.queued + counts.sent + counts.sending > 0;
    Ok((
        s,
        json!({ "counts": counts, "concurrency": c, "jobs": jobs, "trials": trials, "busy": busy }),
    ))
}

/// Follows the queue: the summary again every `every` seconds (on standard error, the screen
/// cleared on a terminal) until Ctrl-C, or with `until_empty` until nothing is queued or with
/// BRAIN. Watching changes nothing; the last view is the command's output.
pub async fn queue_watch(env: &Env, limit: u32, every: u64, until_empty: bool) -> Res {
    use std::io::IsTerminal as _;
    let ctx = signed_in(env).await?;
    let clear = std::io::stderr().is_terminal();
    let every = Duration::from_secs(every.clamp(1, 3_600));
    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);
    loop {
        let (text, data) = summary(&ctx, limit)?;
        let busy = data["busy"].as_bool().unwrap_or(false);
        if until_empty && !busy {
            return Ok(Outcome::ok(
                format!("{}\nNothing queued or with BRAIN.", text.trim_end()),
                data,
            ));
        }
        let secs = pw_store::now_ms().div_euclid(1000).rem_euclid(86_400);
        let at = format!("{:02}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60);
        env.prompt.progress(&format!(
            "{}Queue at {at} UTC · every {}s · Ctrl-C stops watching (nothing is cancelled)\n\n{}",
            if clear { "\x1b[2J\x1b[H" } else { "" },
            every.as_secs(),
            text.trim_end()
        ));
        tokio::select! {
            _ = &mut ctrl_c => return Ok(Outcome::ok(text.trim_end(), data)),
            () = tokio::time::sleep(every) => {}
        }
    }
}

pub async fn submit(env: &Env, alpha_id: &str, fetch: bool, yes: bool, waive: &[String]) -> Res {
    let ctx = signed_in(env).await?;
    let cat = catalog(&ctx);
    for w in waive {
        let (item, reason) = w
            .split_once('=')
            .ok_or_else(|| failure(anyhow::anyhow!("--waive takes item=reason, not {w}")))?;
        race::waive(&ctx.store, alpha_id, item.trim(), reason).map_err(race_failure)?;
    }
    let consultant = match ctx.session.state() {
        pw_session::SessionState::Active(a) => {
            a.permissions.iter().any(|p| p.eq_ignore_ascii_case("CONSULTANT"))
        }
        _ => false,
    };
    if fetch {
        for step in [
            pw_store::race::ReviewStep::Checks,
            pw_store::race::ReviewStep::SelfCorrelation,
            pw_store::race::ReviewStep::ProdCorrelation,
            pw_store::race::ReviewStep::Merged,
        ] {
            if step == pw_store::race::ReviewStep::ProdCorrelation && !consultant {
                continue;
            }
            env.prompt.progress(&format!("Fetching {step:?}…"));
            if !race::fetch_step(&ctx.session, &ctx.store, alpha_id, step)
                .await
                .map_err(race_failure)?
            {
                env.prompt
                    .progress("BRAIN is still computing that step; run again in a minute.");
            }
        }
    }
    let review = race::review(&ctx.store, cat.as_ref(), alpha_id, consultant).map_err(race_failure)?;
    let mut s = String::new();
    for c in &review.checklist {
        let waived = c
            .waiver
            .as_ref()
            .map(|w| format!(" (waived: {})", w.reason))
            .unwrap_or_default();
        let _ = writeln!(s, "{:<8} {}: {}{waived}", c.state, c.label, c.detail);
    }
    if !yes {
        s.push_str(if review.ready {
            "Ready. Run again with --yes to submit."
        } else {
            "Not ready to submit; --fetch fetches every step."
        });
        ctx.flush_calls();
        return Ok(Outcome::ok(s.trim_end(), json!({ "review": review })));
    }
    let outcome = race::submit(&ctx.session, &ctx.store, cat.as_ref(), alpha_id, consultant)
        .await
        .map_err(race_failure)?;
    ctx.flush_calls();
    let line = match &outcome {
        SubmitOutcome::Submitted => format!("Submitted {alpha_id}."),
        SubmitOutcome::Pending => {
            "BRAIN is still processing the submission; check its status after the next alpha sync.".into()
        }
        SubmitOutcome::Refused(m) => format!("BRAIN refused: {m}"),
    };
    s.push_str(&line);
    let review = race::review(&ctx.store, cat.as_ref(), alpha_id, consultant).map_err(race_failure)?;
    Ok(Outcome::ok(
        s.trim_end(),
        json!({ "outcome": outcome, "review": review }),
    ))
}

/// `pitwall robustness`: every instrument with its cost and verdict; `--run` queues them.
pub async fn robustness(env: &Env, alpha_id: &str, run: &[String]) -> Res {
    use pw_auto::robust::{INSTRUMENTS, Instrument};
    let ctx = signed_in(env).await?;
    let cat = catalog(&ctx);
    let mut chosen = Vec::new();
    for r in run {
        if r == "all" {
            chosen.extend(INSTRUMENTS);
        } else {
            chosen.push(Instrument::parse(r).ok_or_else(|| {
                failure(anyhow::anyhow!(
                    "unknown instrument {r}; use plateau, ablation, neutralization, universe, decay, truncation, rank, delay, region or all"
                ))
            })?);
        }
    }
    let mut s = String::new();
    let mut queued = Vec::new();
    if !chosen.is_empty() {
        queued = pw_auto::robust::queue_robustness(&ctx.store, cat.as_ref(), alpha_id, &chosen)
            .map_err(race_failure)?;
        let n = queued.iter().filter(|q| q.trial_id.is_some()).count();
        let _ = writeln!(
            s,
            "Queued {n} diagnostic simulation(s); `pitwall run` sends them."
        );
    }
    let r = pw_auto::robust::robustness(&ctx.store, cat.as_ref(), alpha_id).map_err(race_failure)?;
    let _ = writeln!(
        s,
        "{alpha_id}  Sharpe {}  ·  {} simulation(s) to complete everything",
        r.sharpe.map_or("—".into(), |x| format!("{x:.2}")),
        r.cost
    );
    for i in &r.instruments {
        let _ = writeln!(
            s,
            "{:<8} {} (costs {}): {}",
            i.verdict.state, i.title, i.cost, i.verdict.detail
        );
        for v in &i.variants {
            let _ = writeln!(
                s,
                "           {}  {}",
                v.label,
                match (v.state.as_deref(), v.sharpe) {
                    (_, Some(x)) => format!("Sharpe {x:.2}"),
                    (Some(st), None) => st.to_string(),
                    (None, None) => "not run".to_string(),
                }
            );
        }
        for n in &i.notes {
            let _ = writeln!(s, "           note: {n}");
        }
    }
    for f in &r.free {
        let _ = writeln!(
            s,
            "{:<8} {} (free): {}",
            f.verdict.state, f.label, f.verdict.detail
        );
    }
    ctx.flush_calls();
    Ok(Outcome::ok(
        s.trim_end(),
        json!({ "robustness": r, "queued": queued }),
    ))
}
