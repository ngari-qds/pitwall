//! `alphas sync` and `alphas list`.

use pw_session::SessionError;
use pw_store::alphas::{AlphaFilter, AlphaOrder};
use pw_sync::SyncError;
use serde_json::json;

use crate::{AlphaSort, AlphasCommand, CorrScope, Env, Outcome, failure, signed_in, signed_out};

pub async fn run(env: &Env, cmd: &AlphasCommand) -> Result<Outcome, Outcome> {
    let ctx = signed_in(env).await?;
    let out = match cmd {
        AlphasCommand::Sync {
            full,
            scope,
            status,
            fetch,
        } => {
            let prompt = env.prompt.clone();
            let progress = move |m: &str| prompt.progress(m);
            let options = fetch.options(*full, scope.alpha_scope(status.as_ref()))?;
            let fetched = pw_sync::sync_alphas_from(
                &ctx.session,
                &ctx.store,
                Some(&ctx.governor),
                options.clone(),
                None,
                &progress,
                &|_| {},
            )
            .await;
            // Live submitted alphas are fetched fully: their daily PnL follows.
            let pnl = match &fetched {
                Ok(_) if options.fetches_pnl() => Some(
                    pw_sync::pnl::sync_pnl(
                        &ctx.session,
                        &ctx.store,
                        Some(&ctx.governor),
                        &pw_sync::pnl::PnlSyncOptions {
                            scope: pw_store::alphas::AlphaScope {
                                status: Some("ACTIVE".into()),
                                ..options.scope.clone()
                            },
                            stale_days: Some(2),
                            ..Default::default()
                        },
                        &progress,
                    )
                    .await,
                ),
                _ => None,
            };
            match (fetched, pnl) {
                (Err(SyncError::Session(SessionError::Locked(state))), _)
                | (_, Some(Err(SyncError::Session(SessionError::Locked(state))))) => Err(signed_out(&state)),
                (Err(e), _) | (_, Some(Err(e))) => Err(failure(e.into())),
                (Ok(r), pnl) => Ok(Outcome::ok(
                    format!(
                        "Fetched {} {} alpha{} ({}; {} with parsed code{}) in {} request{}. {} in the warehouse.{}{}",
                        r.stored,
                        r.set.label(),
                        if r.stored == 1 { "" } else { "s" },
                        r.scope,
                        r.hashed,
                        if r.filtered_out > 0 {
                            format!("; {} left out by the filters", r.filtered_out)
                        } else {
                            String::new()
                        },
                        r.pages,
                        if r.pages == 1 { "" } else { "s" },
                        r.total,
                        if r.unreadable > 0 {
                            format!(" {} rows were unreadable; see the log.", r.unreadable)
                        } else {
                            String::new()
                        },
                        match &pnl {
                            Some(Ok(p)) => format!(" Daily PnL stored for {} live alpha(s).", p.stored),
                            _ => String::new(),
                        }
                    ),
                    json!({ "alphas": r, "pnl": pnl.and_then(Result::ok) }),
                )),
            }
        }
        AlphasCommand::Pnl {
            limit,
            ids,
            scope,
            status,
            refresh,
            sets,
            max_requests,
        } => {
            let prompt = env.prompt.clone();
            let progress = move |m: &str| prompt.progress(m);
            let options = pw_sync::pnl::PnlSyncOptions {
                limit: *limit,
                alpha_ids: ids.clone(),
                scope: scope.alpha_scope(status.as_ref()),
                refresh: *refresh,
                stale_days: None,
                sets: sets.clone(),
                max_requests: *max_requests,
            };
            match pw_sync::pnl::sync_pnl(&ctx.session, &ctx.store, Some(&ctx.governor), &options, &progress)
                .await
            {
                Ok(r) => {
                    let mut human = format!(
                        "Stored daily PnL for {} of {} alphas in {} request{}. {} of {} alphas now have PnL.",
                        r.stored,
                        r.requested,
                        r.requests,
                        if r.requests == 1 { "" } else { "s" },
                        r.with_pnl,
                        r.alphas
                    );
                    if r.not_ready > 0 {
                        human.push_str(&format!(
                            "\n{} were still being computed by BRAIN; run again later.",
                            r.not_ready
                        ));
                    }
                    if r.unavailable > 0 {
                        human.push_str(&format!(
                            "\n{} have no PnL record set (for example, failed simulations).",
                            r.unavailable
                        ));
                    }
                    for (set, n) in &r.sets_stored {
                        human.push_str(&format!("\nStored {set} for {n} alphas."));
                    }
                    if r.budget_reached {
                        human.push_str(&format!(
                            "\nStopped at the budget of {} API calls; {} left for the next run.",
                            r.requests, r.left
                        ));
                    }
                    if r.rate_limited {
                        human.push_str("\nBRAIN asked Pitwall to slow down, so the run stopped early; run it again later to continue.");
                    }
                    Ok(Outcome::ok(human, json!(r)))
                }
                Err(SyncError::Session(SessionError::Locked(state))) => Err(signed_out(&state)),
                Err(e) => Err(failure(e.into())),
            }
        }
        AlphasCommand::Edit {
            ids,
            name,
            color,
            description,
            add_tags,
            remove_tags,
        } => {
            let edit = pw_auto::properties::PropertyEdit {
                name: name.clone(),
                color: color.clone(),
                description: description.clone(),
                add_tags: add_tags.clone(),
                remove_tags: remove_tags.clone(),
            };
            let r = pw_auto::properties::edit_properties(
                &ctx.session,
                &ctx.store,
                Some(&ctx.governor),
                ids,
                &edit,
            )
            .await
            .map_err(|e| failure(anyhow::anyhow!("{e}")))?;
            let mut lines = vec![format!(
                "Changed {} alpha(s) on BRAIN; {} not.",
                r.changed, r.failed
            )];
            for o in r.outcomes.iter().filter(|o| !o.ok || o.note.is_some()) {
                lines.push(format!(
                    "  {} {}: {}",
                    if o.ok { "·" } else { "✗" },
                    o.alpha_id,
                    o.note.as_deref().unwrap_or("refused")
                ));
            }
            let body = json!(r);
            if r.changed == 0 {
                Err(failure(anyhow::anyhow!("{}", lines.join("\n"))))
            } else {
                Ok(Outcome::ok(lines.join("\n"), body))
            }
        }
        AlphasCommand::Compare { ids } => {
            let c = ctx.store.compare_alphas(ids).map_err(|e| failure(e.into()))?;
            let f = |v: Option<f64>| v.map_or("—".to_string(), |x| format!("{x:.2}"));
            let mut lines = vec![format!(
                "{:<12} {:>7} {:>7} {:>8} {:>6}  {}",
                "ALPHA", "SHARPE", "FITNESS", "TURNOVER", "PNL D", "SCOPE"
            )];
            for a in &c.alphas {
                let m = a.alpha.is.unwrap_or_default();
                lines.push(format!(
                    "{:<12} {:>7} {:>7} {:>8} {:>6}  {}",
                    a.alpha.alpha_id,
                    f(m.sharpe),
                    f(m.fitness),
                    m.turnover.map_or("—".into(), |t| format!("{:.1}%", t * 100.0)),
                    a.pnl_days,
                    [
                        a.alpha.region.clone(),
                        a.alpha.delay.map(|d| format!("D{d}")),
                        a.alpha.universe.clone()
                    ]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join("·")
                ));
            }
            lines.push(String::new());
            lines.push("Daily PnL correlation (last 4 years shared):".into());
            for (i, a) in c.alphas.iter().enumerate() {
                let row: Vec<String> = c.correlation[i]
                    .iter()
                    .map(|r| r.map_or("   —  ".into(), |x| format!("{x:>6.2}")))
                    .collect();
                lines.push(format!("{:<12} {}", a.alpha.alpha_id, row.join(" ")));
            }
            if !c.years.is_empty() {
                lines.push(String::new());
                lines.push(format!(
                    "Sharpe by year: {}",
                    c.years.iter().map(i32::to_string).collect::<Vec<_>>().join(" ")
                ));
                for a in &c.alphas {
                    let by: Vec<String> = c
                        .years
                        .iter()
                        .map(|y| {
                            a.years
                                .iter()
                                .find(|x| x.year == *y)
                                .and_then(|x| x.sharpe)
                                .map_or("  —  ".into(), |s| format!("{s:>5.2}"))
                        })
                        .collect();
                    lines.push(format!("{:<12} {}", a.alpha.alpha_id, by.join(" ")));
                }
            }
            Ok(Outcome::ok(lines.join("\n"), json!(c)))
        }
        AlphasCommand::Yearly { alpha_id, fetch } => {
            let name = pw_sync::pnl::YEARLY_STATS;
            if *fetch
                || ctx
                    .store
                    .recordset(alpha_id, name)
                    .map_err(|e| failure(e.into()))?
                    .is_none()
            {
                let options = pw_sync::pnl::PnlSyncOptions {
                    alpha_ids: vec![alpha_id.clone()],
                    sets: vec![name.to_string()],
                    ..pw_sync::pnl::PnlSyncOptions::default()
                };
                let quiet = |_: &str| {};
                match pw_sync::pnl::sync_pnl(&ctx.session, &ctx.store, Some(&ctx.governor), &options, &quiet)
                    .await
                {
                    Ok(_) => {}
                    Err(SyncError::Session(SessionError::Locked(state))) => return Err(signed_out(&state)),
                    Err(e) => return Err(failure(e.into())),
                }
                ctx.flush_calls();
            }
            let Some(set) = ctx
                .store
                .recordset(alpha_id, name)
                .map_err(|e| failure(e.into()))?
            else {
                return Err(failure(anyhow::anyhow!(
                    "BRAIN has no yearly statistics for {alpha_id} yet (it may still be computing them; try again shortly)"
                )));
            };
            let t = &set.table;
            let mut lines = vec![
                t.columns
                    .iter()
                    .map(|c| format!("{:>10}", c.name))
                    .collect::<Vec<_>>()
                    .join(" "),
            ];
            for r in &t.rows {
                lines.push(
                    r.iter()
                        .map(|v| match v {
                            serde_json::Value::Number(n) => {
                                let x = n.as_f64().unwrap_or(f64::NAN);
                                if x.fract() == 0.0 && x.abs() < 1e7 {
                                    format!("{x:>10.0}")
                                } else if x.abs() >= 1e4 {
                                    format!("{x:>10.3e}")
                                } else {
                                    format!("{x:>10.4}")
                                }
                            }
                            serde_json::Value::Null => format!("{:>10}", "—"),
                            other => format!("{:>10}", other.as_str().unwrap_or_default()),
                        })
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
            Ok(Outcome::ok(lines.join("\n"), json!(set)))
        }
        AlphasCommand::Explain { alpha_id } => {
            let catalog = crate::race::catalog(&ctx);
            let (crew, who) = pw_auto::connect_crew(ctx.store.clone(), &crate::research::keys(env)).await;
            let x = pw_auto::explain::explain(&ctx.store, catalog.as_ref(), crew.as_ref(), &who, alpha_id)
                .await
                .map_err(crate::race::race_failure)?;
            ctx.flush_calls();
            let mut lines = vec![format!("{alpha_id}: {}", x.expression)];
            for f in &x.findings {
                lines.push(format!(
                    "  [{}] {} {}",
                    match f.level.as_str() {
                        "fail" => "fails",
                        "warn" => "watch",
                        _ => "ok",
                    },
                    f.topic,
                    f.text
                ));
                if !f.remedy.is_empty() {
                    lines.push(format!("         {}", f.remedy));
                }
            }
            if let Some(d) = &x.diagnosis {
                lines.push(format!("\n{}:\n  {d}", x.crew));
            }
            for r in &x.rewrites {
                lines.push(format!(
                    "  rewrite: {}  (decay {}, {}) · {} · {}",
                    r.expression, r.settings.decay, r.settings.neutralization, r.change, r.why
                ));
            }
            if x.dropped > 0 {
                lines.push(format!("  {} rewrite(s) did not pass the checks", x.dropped));
            }
            if let Some(e) = &x.error {
                lines.push(format!("\n{e}"));
            }
            Ok(Outcome::ok(lines.join("\n"), json!(x)))
        }
        AlphasCommand::Correlated { alpha_id, scope, top } => {
            let scope = match scope {
                CorrScope::SameRegion => pw_store::integrity::CorrelationScope::SameRegion,
                CorrScope::Submitted => pw_store::integrity::CorrelationScope::Submitted,
                CorrScope::All => pw_store::integrity::CorrelationScope::All,
            };
            match ctx
                .store
                .local_correlations(alpha_id, scope, *top)
                .map_err(|e| failure(e.into()))?
            {
                None => Err(failure(anyhow::anyhow!(
                    "{alpha_id} has no daily PnL yet; run `pitwall alphas pnl --id {alpha_id}`"
                ))),
                Some(rows) if rows.is_empty() => Ok(Outcome::ok(
                    "No other alphas with daily PnL in this scope.",
                    json!({ "correlated": [] }),
                )),
                Some(rows) => {
                    let mut lines = vec![format!(
                        "{:<12} {:>7} {:>6} {:>7}  {}",
                        "ALPHA", "ρ", "DAYS", "SHARPE", "STATUS"
                    )];
                    for c in &rows {
                        lines.push(format!(
                            "{:<12} {:>7.3} {:>6} {:>7}  {}",
                            c.alpha_id,
                            c.rho,
                            c.observations,
                            c.sharpe.map_or("—".into(), |s| format!("{s:.2}")),
                            c.status.as_deref().unwrap_or("?")
                        ));
                    }
                    lines.push("BRAIN's self-correlation check uses 0.7 against your submitted alphas (--scope submitted).".into());
                    Ok(Outcome::ok(lines.join("\n"), json!({ "correlated": rows })))
                }
            }
        }
        AlphasCommand::Integrity { alpha_id, days } => {
            match ctx
                .store
                .family_integrity(alpha_id, *days)
                .map_err(|e| failure(e.into()))?
            {
                None => Ok(Outcome::ok(
                    format!(
                        "{alpha_id} has no in-sample Sharpe or no parsed code, so it has no family to judge."
                    ),
                    json!(null),
                )),
                Some(f) => {
                    let verdict = if f.deflated >= 0.95 {
                        "likely skill"
                    } else if f.deflated >= 0.5 {
                        "more likely skill than luck, not conclusive"
                    } else {
                        "indistinguishable from the best of many tries"
                    };
                    let method = match f.method {
                        pw_store::integrity::Method::DailyPnl => "from daily PnL",
                        pw_store::integrity::Method::AnnualisedSharpe => "approximate: daily PnL not synced",
                    };
                    let mut human = format!(
                        "{} · Sharpe {:.2} · #{} of {} in its family (best {:.2}) · {method}\n\
                         Luck benchmark   {:.2}   (expected best Sharpe of {} unskilled tries)\n\
                         Deflated Sharpe  {:.3}  ({verdict})\n\
                         PSR vs zero      {:.3}  (ignores the search; what most tools show)\n\nAssumptions:",
                        f.alpha_id,
                        f.sharpe,
                        f.rank,
                        f.family_size,
                        f.family_best,
                        f.luck_benchmark,
                        f.family_size,
                        f.deflated,
                        f.psr_zero
                    );
                    for a in &f.assumptions {
                        human.push_str(&format!("\n  - {a}"));
                    }
                    Ok(Outcome::ok(human, json!(f)))
                }
            }
        }
        AlphasCommand::List {
            kind,
            region,
            delay,
            universe,
            status,
            min_sharpe,
            min_fitness,
            code,
            tag,
            color,
            sort,
            limit,
        } => {
            let filter = AlphaFilter {
                kind: kind.as_ref().map(|k| k.to_ascii_uppercase()),
                region: region.as_ref().map(|r| r.to_ascii_uppercase()),
                delay: *delay,
                universe: universe.as_ref().map(|u| u.to_ascii_uppercase()),
                status: status.as_ref().map(|s| s.to_ascii_uppercase()),
                family_hash: None,
                min_sharpe: *min_sharpe,
                min_fitness: *min_fitness,
                code_contains: code.clone(),
                tag: tag.clone(),
                color: color.as_ref().map(|c| c.to_ascii_uppercase()),
                name_contains: None,
                ids: None,
                order: match sort {
                    AlphaSort::Newest => AlphaOrder::Newest,
                    AlphaSort::Oldest => AlphaOrder::Oldest,
                    AlphaSort::Sharpe => AlphaOrder::SharpeDesc,
                    AlphaSort::Fitness => AlphaOrder::FitnessDesc,
                },
                limit: Some(*limit),
                offset: None,
                ..Default::default()
            };
            let rows = ctx.store.alphas(&filter).map_err(|e| failure(e.into()))?;
            let num = |v: Option<f64>, d: usize| v.map_or_else(|| "—".to_string(), |x| format!("{x:.d$}"));
            let human = if rows.is_empty() {
                "No alphas match. Has `pitwall alphas sync` run?".to_string()
            } else {
                let mut lines = vec![format!(
                    "{:<10} {:<12} {:>7} {:>7} {:>8}  {:<11} {}",
                    "ID", "SCOPE", "SHARPE", "FITNESS", "TURNOVER", "STATUS", "CODE"
                )];
                for r in &rows {
                    let m = r.is.unwrap_or_default();
                    let scope = format!(
                        "{}·{}·{}",
                        r.region.as_deref().unwrap_or("?"),
                        r.delay.map_or("?".into(), |d| d.to_string()),
                        r.universe.as_deref().unwrap_or("?")
                    );
                    let text = match (&r.selection, &r.combo) {
                        (Some(sel), Some(combo)) if r.code.as_deref().unwrap_or("").is_empty() => {
                            format!("SUPER {sel} → {combo}")
                        }
                        _ => r.code.clone().unwrap_or_default(),
                    };
                    let code: String = text.chars().take(60).collect();
                    lines.push(format!(
                        "{:<10} {:<12} {:>7} {:>7} {:>8}  {:<11} {}",
                        r.alpha_id,
                        scope,
                        num(m.sharpe, 2),
                        num(m.fitness, 2),
                        num(m.turnover.map(|t| t * 100.0), 1) + "%",
                        r.status.as_deref().unwrap_or("?"),
                        code
                    ));
                }
                lines.join("\n")
            };
            Ok(Outcome::ok(human, json!({ "alphas": rows })))
        }
    };
    ctx.flush_calls();
    out
}
