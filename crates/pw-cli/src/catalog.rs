//! `catalog sync`, `status`, `search`, and the data intelligence commands: `datasets`, `dataset`,
//! `changes`, `watch`, `dossier` and `probe`.

use std::fmt::Write as _;

use pw_session::SessionError;
use pw_store::catalog::ScopeKey;
use pw_sync::SyncError;
use pw_sync::catalog::{CatalogMode, CatalogSyncOptions, sync_access, sync_catalog};
use serde_json::json;

use crate::{CatalogCommand, CatalogHow, Ctx, Env, Outcome, ScopeArgs, failure, signed_in, signed_out};

pub(crate) fn sync_failure(e: SyncError) -> Outcome {
    match e {
        SyncError::Session(SessionError::Locked(state)) => signed_out(&state),
        e => failure(anyhow::anyhow!("{e}")),
    }
}

/// The scopes the flags select among those the account may use (fetching access first if needed).
pub(crate) async fn chosen_scopes(env: &Env, ctx: &Ctx, scope: &ScopeArgs) -> Result<Vec<ScopeKey>, Outcome> {
    let err = |e: pw_store::StoreError| failure(e.into());
    if ctx.store.access().map_err(err)?.is_empty() {
        env.prompt.progress("Fetching what this account may use…");
        sync_access(&ctx.session, &ctx.store, Some(&ctx.governor))
            .await
            .map_err(sync_failure)?;
    }
    let all = ctx.store.accessible_scopes().map_err(err)?;
    let chosen: Vec<ScopeKey> = all.iter().filter(|s| scope.matches(s)).cloned().collect();
    if chosen.is_empty() {
        let listed: Vec<String> = all.iter().take(16).map(ScopeKey::label).collect();
        return Err(failure(anyhow::anyhow!(
            "this account has no scope matching {}; it may use: {}",
            scope.describe(),
            listed.join(", ")
        )));
    }
    Ok(chosen)
}

pub(crate) fn options(scopes: Vec<ScopeKey>, how: &CatalogHow) -> CatalogSyncOptions {
    CatalogSyncOptions {
        scopes,
        fields: how.fields,
        mode: match (how.missing, how.stale) {
            (true, _) => CatalogMode::Missing,
            (false, Some(days)) => CatalogMode::Stale { days },
            _ => CatalogMode::All,
        },
        datasets: how.datasets.clone(),
        exact: how.exact,
    }
}

pub async fn run(env: &Env, cmd: &CatalogCommand) -> Result<Outcome, Outcome> {
    let ctx = signed_in(env).await?;
    let err = |e: pw_store::StoreError| failure(e.into());
    let out = match cmd {
        CatalogCommand::Sync { scope, how } => {
            let scopes = chosen_scopes(env, &ctx, scope).await?;
            let opts = options(scopes, how);
            let prompt = env.prompt.clone();
            let progress = move |m: &str| prompt.progress(m);
            let done = |_: &pw_sync::catalog::CatalogCheckpoint, _: &pw_sync::catalog::CatalogSyncReport| {};
            let r = sync_catalog(
                &ctx.session,
                &ctx.store,
                Some(&ctx.governor),
                &opts,
                &mut Default::default(),
                &progress,
                &done,
            )
            .await
            .map_err(sync_failure);
            ctx.flush_calls();
            let r = r?;
            let human = format!(
                "Synced {} operators and {} datasets{} across {} scope(s){}.",
                r.operators,
                r.datasets,
                if how.fields {
                    format!(" and {} fields", r.fields)
                } else {
                    String::new()
                },
                r.scopes_synced.len(),
                if r.scopes_skipped.is_empty() {
                    String::new()
                } else {
                    format!("; {} already current", r.scopes_skipped.len())
                }
            ) + &if r.fetches_saved > 0 {
                format!(
                    " Shared datasets across universes saved {} field fetches.",
                    r.fetches_saved
                )
            } else {
                String::new()
            };
            Ok(Outcome::ok(human, json!(r)))
        }
        CatalogCommand::Status => {
            let access = ctx.store.access().map_err(err)?;
            let status = ctx.store.scope_status().map_err(err)?;
            let mut s = String::new();
            if access.is_empty() {
                s.push_str("Access not fetched yet: run `pitwall sync access`.\n");
            }
            let _ = writeln!(
                s,
                "{:<26} {:>8} {:>8} {:>8} {:>8}  categories",
                "scope", "datasets", "fields", "alphas", "with pnl"
            );
            for x in &status {
                let _ = writeln!(
                    s,
                    "{:<26} {:>8} {:>8} {:>8} {:>8}  {}",
                    x.label,
                    x.datasets,
                    x.fields,
                    x.alphas,
                    x.alphas_with_pnl,
                    x.categories.join(", ")
                );
            }
            Ok(Outcome::ok(
                s.trim_end(),
                json!({ "access": access, "scopes": status }),
            ))
        }
        CatalogCommand::Datasets => {
            let cards = ctx.store.datasets_overview().map_err(err)?;
            let mut s = String::new();
            for c in &cards {
                let _ = writeln!(
                    s,
                    "{:<24} {:<14} {:>3} scope(s) {:>5} fields  coverage {:<5} users {:<6} mine {:<4}{}",
                    c.id,
                    c.category.as_deref().unwrap_or("-"),
                    c.scopes,
                    c.fields,
                    c.best_coverage
                        .map_or("-".into(), |x| format!("{:.0}%", x * 100.0)),
                    c.user_count.map_or("-".into(), |x| x.to_string()),
                    c.used_by_me,
                    if c.new_fields > 0 {
                        format!("  {} new", c.new_fields)
                    } else {
                        String::new()
                    }
                );
            }
            if cards.is_empty() {
                s.push_str("No datasets yet. `pitwall catalog sync` fetches them.");
            }
            Ok(Outcome::ok(s.trim_end(), json!({ "datasets": cards })))
        }
        CatalogCommand::Dataset { id } => {
            let p = ctx.store.dataset_page(id).map_err(err)?;
            let mut s = format!(
                "{} · {} · {}\n{}\n",
                p.id,
                p.name.as_deref().unwrap_or("-"),
                p.category.as_deref().unwrap_or("-"),
                p.description.as_deref().unwrap_or("")
            );
            let _ = writeln!(
                s,
                "Your alphas using it: {} ({} live)",
                p.used_by_me.alphas, p.used_by_me.active
            );
            for sc in &p.scopes {
                let _ = writeln!(
                    s,
                    "  {:<28} coverage {:<5} {}/{} fields fetched  value {}",
                    sc.scope,
                    sc.coverage.map_or("-".into(), |x| format!("{:.0}%", x * 100.0)),
                    sc.fields_fetched,
                    sc.field_count.map_or("?".into(), |x| x.to_string()),
                    sc.value_score.map_or("-".into(), |x| format!("{x:.1}"))
                );
            }
            for py in &p.pyramids {
                let _ = writeln!(
                    s,
                    "  pyramid {}·D{}·{}: {}",
                    py.region,
                    py.delay,
                    py.category,
                    if py.live > 0 {
                        format!("{} live alpha(s)", py.live)
                    } else {
                        "you have none yet".into()
                    }
                );
            }
            for f in p.families.iter().take(20) {
                let _ = writeln!(s, "  family {} ({}): try one first", f.stem, f.members.len());
            }
            let _ = writeln!(s, "{} field(s)", p.fields.len());
            Ok(Outcome::ok(s.trim_end(), json!({ "dataset": p })))
        }
        CatalogCommand::Changes { days } => {
            let since = pw_store::now_ms() - i64::from((*days).clamp(1, 3650)) * 86_400_000;
            let changes = ctx.store.catalog_changes(since, 2000).map_err(err)?;
            let mut s = String::new();
            for c in &changes {
                let _ = writeln!(
                    s,
                    "{:<16} {:<40} {:<16} {}",
                    c.kind,
                    c.item_id,
                    c.dataset_id.as_deref().unwrap_or("-"),
                    c.scope
                );
            }
            if changes.is_empty() {
                let _ = write!(s, "No catalog changes in the last {days} day(s).");
            }
            Ok(Outcome::ok(s.trim_end(), json!({ "changes": changes })))
        }
        CatalogCommand::Watch => {
            let w = ctx.store.decommission_watch().map_err(err)?;
            let mut s = String::new();
            for a in &w.at_risk {
                let _ = writeln!(
                    s,
                    "{:<12} {:<12} {:<28} uses {}",
                    a.alpha_id,
                    a.status.as_deref().unwrap_or("-"),
                    a.scope,
                    a.fields.join(", ")
                );
            }
            let _ = write!(
                s,
                "{} alpha(s) at risk · {} already decommissioned · {} removal(s) seen in the catalog",
                w.at_risk.len(),
                w.decommissioned,
                w.removals
            );
            Ok(Outcome::ok(s.trim_end(), json!({ "watch": w })))
        }
        CatalogCommand::Dossier { field, scope, run } => {
            let scopes = chosen_scopes(env, &ctx, scope).await?;
            let Some(sc) = scopes
                .iter()
                .find(|s| ctx.store.field_in_scope(field, s).ok().flatten().is_some())
                .cloned()
            else {
                return Err(failure(anyhow::anyhow!(
                    "{field} is not listed in {}; `pitwall catalog sync --fields` fetches fields",
                    scope.describe()
                )));
            };
            let cat = crate::race::catalog(&ctx);
            let mut s = String::new();
            if let Some(r) = run {
                let q = pw_auto::probes::queue_dossier(&ctx.store, cat.as_ref(), field, &sc, r == "full")
                    .map_err(|e| failure(anyhow::anyhow!("{e}")))?;
                let n = q.iter().filter(|x| x.trial_id.is_some()).count();
                let _ = writeln!(s, "Queued {n} probe simulation(s); `pitwall run` sends them.");
            }
            let d = pw_auto::probes::dossier(&ctx.store, cat.as_ref(), field, &sc)
                .map_err(|e| failure(anyhow::anyhow!("{e}")))?;
            let _ = writeln!(
                s,
                "{} · {} · {} · coverage {}",
                d.field,
                d.kind,
                d.scope,
                d.coverage.map_or("-".into(), |x| format!("{:.0}%", x * 100.0))
            );
            for p in &d.probes {
                let _ = writeln!(
                    s,
                    "  {:<24} {}",
                    p.name,
                    match (p.share, p.state.as_deref()) {
                        (Some(x), _) => format!("{:.0}% of covered instruments", x * 100.0),
                        (None, Some(st)) => st.to_string(),
                        (None, None) => "not run".into(),
                    }
                );
            }
            match &d.frequency {
                Some(f) => {
                    let _ = writeln!(
                        s,
                        "Updates: {f}. Backfill {}; windows {}.",
                        d.backfill.as_deref().unwrap_or("-"),
                        d.windows.as_deref().unwrap_or("-")
                    );
                }
                None => {
                    let _ = writeln!(
                        s,
                        "Not measured yet: the quick dossier costs {}, the full one {}.",
                        d.quick_cost, d.full_cost
                    );
                }
            }
            for n in &d.notes {
                let _ = writeln!(s, "  {n}");
            }
            ctx.flush_calls();
            Ok(Outcome::ok(s.trim_end(), json!({ "dossier": d })))
        }
        CatalogCommand::Transfer { from, to } => {
            let parse = |s: &str| -> Result<ScopeKey, Outcome> {
                let parts: Vec<&str> = s.split(['/', '·']).collect();
                let (it, rest) = match parts.len() {
                    4 => (parts[0].to_ascii_uppercase(), &parts[1..]),
                    3 => ("EQUITY".to_string(), &parts[..]),
                    _ => {
                        return Err(failure(anyhow::anyhow!(
                            "give a scope as REGION/DELAY/UNIVERSE, not {s}"
                        )));
                    }
                };
                let delay = rest[1]
                    .trim_start_matches(['D', 'd'])
                    .parse::<u8>()
                    .map_err(|_| failure(anyhow::anyhow!("not a delay: {}", rest[1])))?;
                Ok(ScopeKey::new(
                    &it,
                    &rest[0].to_ascii_uppercase(),
                    delay,
                    &rest[2].to_ascii_uppercase(),
                ))
            };
            let (a, b) = (parse(from)?, parse(to)?);
            let t = ctx.store.transfer_study(&a, &b).map_err(err)?;
            let mut s = format!(
                "{} → {}: {} field(s) in both, {} only in the first, {} only in the second.\n",
                t.from, t.to, t.both, t.only_from, t.only_to
            );
            for d in t.datasets.iter().filter(|d| d.both > 0) {
                let _ = writeln!(
                    s,
                    "  {:<24} {:>5} shared  {:>5} only here  {:>5} only there",
                    d.dataset_id, d.both, d.only_from, d.only_to
                );
            }
            if !t.portable_alphas.is_empty() {
                let _ = writeln!(
                    s,
                    "Your alphas that could move as they are: {}",
                    t.portable_alphas.join(", ")
                );
            }
            Ok(Outcome::ok(s.trim_end(), json!({ "transfer": t })))
        }
        CatalogCommand::Probe { dataset, scope, yes } => {
            let scopes = chosen_scopes(env, &ctx, scope).await?;
            let Some(sc) = scopes
                .iter()
                .find(|s| {
                    ctx.store
                        .dataset_ids(s)
                        .map(|d| d.contains(dataset))
                        .unwrap_or(false)
                })
                .cloned()
            else {
                return Err(failure(anyhow::anyhow!(
                    "{dataset} is not listed in {}",
                    scope.describe()
                )));
            };
            let cat = crate::race::catalog(&ctx);
            let plan = pw_auto::probes::dataset_probe_plan(&ctx.store, cat.as_ref(), dataset, &sc)
                .map_err(|e| failure(anyhow::anyhow!("{e}")))?;
            let mut s = format!(
                "{dataset} in {}: {} field(s) to probe ({} stand-ins for their family), {} simulation(s).",
                sc.label(),
                plan.fields.len(),
                plan.represented,
                plan.cost
            );
            let mut queued = 0;
            if *yes {
                queued = pw_auto::probes::queue_dataset_probes(&ctx.store, cat.as_ref(), dataset, &sc)
                    .map_err(|e| failure(anyhow::anyhow!("{e}")))?;
                let _ = write!(s, "\nQueued {queued}; `pitwall run` sends them.");
            } else if plan.cost > 0 {
                s.push_str("\nRun again with --yes to queue them.");
            }
            ctx.flush_calls();
            Ok(Outcome::ok(s, json!({ "plan": plan, "queued": queued })))
        }
        CatalogCommand::Search { query, scope, limit } => {
            let scopes: Vec<ScopeKey> = if scope.is_empty() {
                vec![]
            } else {
                let mut known = ctx.store.accessible_scopes().map_err(err)?;
                for s in ctx.store.catalog_scopes().map_err(err)? {
                    if !known.contains(&s) {
                        known.push(s);
                    }
                }
                known.into_iter().filter(|s| scope.matches(s)).collect()
            };
            let mut hits = Vec::new();
            if scope.is_empty() {
                hits = ctx.store.search_fields(query, None, *limit).map_err(err)?;
            } else {
                for s in &scopes {
                    for h in ctx.store.search_fields(query, Some(s), *limit).map_err(err)? {
                        if !hits.iter().any(|x: &pw_store::catalog::FieldHit| x.id == h.id) {
                            hits.push(h);
                        }
                    }
                }
                hits.truncate(*limit as usize);
            }
            let human = if hits.is_empty() {
                format!(
                    "No fields match \"{query}\" in {}. Has `pitwall catalog sync --fields` run?",
                    scope.describe()
                )
            } else {
                hits.iter()
                    .map(|h| {
                        format!(
                            "{:<40} {:<7} {:<12} {}",
                            h.id,
                            h.kind,
                            h.dataset_id.as_deref().unwrap_or("-"),
                            h.description.as_deref().unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            Ok(Outcome::ok(human, json!({ "hits": hits })))
        }
    };
    ctx.flush_calls();
    out
}
