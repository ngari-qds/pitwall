//! `pitwall sync …`: the same resumable sync jobs the desktop app's Data screen runs. By default a
//! job is queued and run right here; `--queue` only queues it.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pw_sync::jobs::{
    JobOutcome, SyncJob, queue_everything, queue_sync, run_queued_syncs, run_sync_now, sync_tasks,
};
use pw_sync::pnl::PnlSyncOptions;
use serde_json::json;

use crate::catalog::{chosen_scopes, options, sync_failure};
use crate::{Ctx, Env, Outcome, SyncCommand, SyncRun, failure, signed_in};

type Res = Result<Outcome, Outcome>;

const OWNER: &str = "cli";

fn stop_on_ctrl_c(env: &Env) -> (Arc<AtomicBool>, tokio::task::JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let prompt = env.prompt.clone();
    let watcher = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            prompt.progress("Stopping; the job resumes from here next time.");
            flag.store(true, Ordering::Relaxed);
        }
    });
    (stop, watcher)
}

async fn queue_and_run(env: &Env, ctx: &Ctx, job: SyncJob, run: &SyncRun) -> Res {
    let id = queue_sync(&ctx.store, &job).map_err(sync_failure)?;
    if run.queue {
        return Ok(Outcome::ok(
            format!(
                "Queued {id}: {}. The desktop app or `pitwall sync run` runs it.",
                job.title()
            ),
            json!({ "task": id, "queued": true }),
        ));
    }
    env.prompt.progress(&job.title());
    let (stop, watcher) = stop_on_ctrl_c(env);
    let outcome = run_sync_now(&ctx.session, &ctx.store, Some(&ctx.governor), &id, OWNER, &stop).await;
    watcher.abort();
    ctx.flush_calls();
    let outcome = outcome.map_err(sync_failure)?;
    let result = ctx
        .store
        .task(&id)
        .ok()
        .and_then(|t| t.checkpoint.get("result").cloned());
    let body = json!({ "task": id, "outcome": outcome, "result": result });
    match outcome {
        JobOutcome::Done(m) => Ok(Outcome::ok(m, body)),
        JobOutcome::Waiting(r) => Ok(Outcome::ok(
            format!(
                "The job waits ({r}); it resumes by itself in the desktop app or with `pitwall sync run`."
            ),
            body,
        )),
        JobOutcome::Stopped => Ok(Outcome::ok("Stopped; the work so far is kept.", body)),
        JobOutcome::Failed(m) => Err(failure(anyhow::anyhow!("{m}"))),
    }
}

pub async fn run(env: &Env, cmd: &SyncCommand) -> Res {
    let ctx = signed_in(env).await?;
    match cmd {
        SyncCommand::Access { run } => queue_and_run(env, &ctx, SyncJob::Access, run).await,
        SyncCommand::Account { run } => queue_and_run(env, &ctx, SyncJob::Account, run).await,
        SyncCommand::Catalog { scope, how, run } => {
            let scopes = if scope.is_empty() {
                vec![]
            } else {
                chosen_scopes(env, &ctx, scope).await?
            };
            queue_and_run(env, &ctx, SyncJob::Catalog(options(scopes, how)), run).await
        }
        SyncCommand::Alphas {
            scope,
            status,
            full,
            fetch,
            run,
        } => {
            let job = SyncJob::Alphas(fetch.options(*full, scope.alpha_scope(status.as_ref()))?);
            queue_and_run(env, &ctx, job, run).await
        }
        SyncCommand::Pnl {
            scope,
            status,
            limit,
            alpha_ids,
            refresh,
            sets,
            max_requests,
            run,
        } => {
            let job = SyncJob::Pnl(PnlSyncOptions {
                limit: *limit,
                alpha_ids: alpha_ids.clone(),
                scope: scope.alpha_scope(status.as_ref()),
                refresh: *refresh,
                sets: sets.clone(),
                max_requests: *max_requests,
                ..PnlSyncOptions::default()
            });
            queue_and_run(env, &ctx, job, run).await
        }
        SyncCommand::All { fields, run } => {
            let ids = queue_everything(&ctx.store, *fields).map_err(sync_failure)?;
            if run.queue {
                return Ok(Outcome::ok(
                    format!("Queued {} sync jobs.", ids.len()),
                    json!({ "tasks": ids }),
                ));
            }
            run_all(env, &ctx).await
        }
        SyncCommand::Jobs { limit } => {
            let tasks = sync_tasks(&ctx.store, *limit).map_err(sync_failure)?;
            let mut s = String::new();
            for t in &tasks {
                let _ = writeln!(
                    s,
                    "{}  {:<9} {}{}",
                    t.id,
                    t.state.as_str(),
                    t.title,
                    if t.progress.message.is_empty() {
                        String::new()
                    } else {
                        format!("\n    {}", t.progress.message)
                    }
                );
            }
            if tasks.is_empty() {
                s.push_str("No sync jobs yet. `pitwall sync all` queues and runs everything.");
            }
            Ok(Outcome::ok(s.trim_end(), json!(tasks)))
        }
        SyncCommand::Run => run_all(env, &ctx).await,
    }
}

async fn run_all(env: &Env, ctx: &Ctx) -> Res {
    let (stop, watcher) = stop_on_ctrl_c(env);
    env.prompt.progress("Running queued sync jobs…");
    let ran = run_queued_syncs(&ctx.session, &ctx.store, Some(&ctx.governor), OWNER, &stop).await;
    watcher.abort();
    ctx.flush_calls();
    let ran = ran.map_err(sync_failure)?;
    let tasks = sync_tasks(&ctx.store, 10).map_err(sync_failure)?;
    let mut s = format!("Ran {ran} sync job(s).\n");
    for t in tasks.iter().take(ran.max(1)) {
        let _ = writeln!(s, "{:<9} {}: {}", t.state.as_str(), t.title, t.progress.message);
    }
    Ok(Outcome::ok(s.trim_end(), json!({ "ran": ran, "tasks": tasks })))
}
